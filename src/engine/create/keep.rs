//! Saves drafts, so that no typed word gets lost.

use std::mem;

use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::timeout;
use uuid::Uuid;

use super::claim::{Claimed, STALE, Typed};
use super::desk::{DISK_LIMIT, Entry, at_stage, remarks};
use super::{Account, Engine, GONE, IS_SENT, NO_DRAFTS, State};
use crate::domain::StoryAnswer;
use crate::engine::text::{REPORT, SLOW_DISK};
use crate::story_draft::{Draft, DraftError, DraftStage, DraftStore, Removal, Saved};

/// What a save did: the new state of the draft, or why it wasn't saved and the
/// draft that has the text now.
pub(super) type Kept = Result<(Draft, Saved), (Uuid, String)>;

/// What the disk says about a save, and what else is there if the draft became
/// another one.
pub(super) type Written = (Result<Saved, DraftError>, Vec<Draft>);

/// What the disk says about a removal.
type Removed = Result<Removal, DraftError>;

/// A step that nobody waits for any more, but that may still work.
pub enum Late {
    Save(JoinHandle<Written>),
    Removal(JoinHandle<Removed>),
}

/// Why there is no word from the disk yet.
pub(super) enum Unwritten {
    Late(Late),
    Broken,
}

impl Engine {
    /// Saves what was typed.
    pub(super) async fn keep(&self, account: &Account, id: Uuid, typed: Typed<'_>) -> StoryAnswer {
        let claim = match self.claim(account, id, typed).await {
            Claimed::Draft(claim) => claim,
            // There is nothing to save.
            Claimed::Created(_) => {
                self.remove_texts(&typed.typing.edited).await;
                return StoryAnswer::Kept {
                    id,
                    remarks: Vec::new(),
                    moved: None,
                };
            }
        };
        if let Some(sent) = self.sent_draft(account, claim.id) {
            // With the same text, or there would be another draft.
            self.remove_texts(&typed.typing.edited).await;
            return StoryAnswer::Kept {
                id: sent.id,
                remarks: remarks(&sent),
                moved: claim.moved,
            };
        }
        let saved = self.save_draft(account, claim.id, |draft| typed.in_draft(draft));
        match saved.await {
            Ok((draft, saved)) => {
                self.remove_texts(&typed.typing.edited).await;
                StoryAnswer::Kept {
                    id: draft.id,
                    remarks: remarks(&draft),
                    moved: claim.moved.or(saved.copied.map(|_| STALE.into())),
                }
            }
            Err((id, why)) => StoryAnswer::NotSent { id, why },
        }
    }

    fn sent_draft(&self, account: &Account, id: Uuid) -> Option<Draft> {
        let mut state = self.lock();
        let entry = state.new_stories.find(id, account.as_ref())?;
        (entry.draft.stage == DraftStage::Sent).then(|| entry.draft.clone())
    }

    /// Saves the draft after this change. The caller has its turn. Without a
    /// save, the draft in memory has the new text, but the old stage.
    pub(super) async fn save_draft(
        &self,
        account: &Account,
        id: Uuid,
        change: impl FnOnce(&Draft) -> Draft + Send,
    ) -> Kept {
        let gone = || (id, GONE.to_string());
        let desk = self.desk().ok_or_else(gone)?;
        let is_settled = self.settle_late(account, id).await;
        let (before, draft) = {
            let mut state = self.lock();
            let entry = state
                .new_stories
                .find(id, account.as_ref())
                .ok_or_else(gone)?;
            let draft = change(&entry.draft);
            if entry.draft.stage == DraftStage::Sent && draft.stage == DraftStage::Sent {
                return Err((id, IS_SENT.into()));
            }
            (entry.draft.clone(), draft)
        };
        let written = match is_settled {
            Ok(()) => write(desk.store.clone(), draft.clone()).await,
            Err(late) => Err(late),
        };
        let mut state = self.lock();
        let result = match written {
            Ok((Ok(saved), others)) => {
                let draft = draft.after(&saved);
                state.replace_draft(id, account, draft.clone());
                for other in others {
                    state.take_draft(Some(other));
                }
                Ok((draft, saved))
            }
            Ok((Err(error), _)) => {
                let why = error.to_string();
                let typed = before.with_typed(&draft);
                Err((state.take_failure(id, account, typed, error), why))
            }
            Err(unwritten) => {
                state.replace_draft(id, account, before.with_typed(&draft));
                let why = state.note_unwritten(id, account, unwritten);
                Err((id, why.into()))
            }
        };
        if !state.stop.is_on {
            self.publish_news(&mut state);
        }
        result
    }

    /// Removes what the disk has of this draft. The caller has its turn.
    pub(super) async fn remove_from_disk(&self, draft: &Draft) -> Result<Removed, String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, gone) = (desk.store.clone(), draft.clone());
        let removal = spawn_blocking(move || store.remove(&gone));
        let removed = follow(removal, Late::Removal).await;
        removed.map_err(|unwritten| {
            let mut why = REPORT;
            self.change(|state| {
                if matches!(unwritten, Unwritten::Broken) {
                    state.forget_save(draft.id, &draft.account);
                }
                why = state.note_unwritten(draft.id, &draft.account, unwritten);
            });
            why.into()
        })
    }

    /// Waits for a save or a removal that took too long, and takes what it did.
    /// Without this, the draft on disk would look like that of another window, or a
    /// removal would take what was saved since.
    pub(super) async fn settle_late(&self, account: &Account, id: Uuid) -> Result<(), Unwritten> {
        let late = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref());
            entry.and_then(|entry| {
                entry.is_going = matches!(entry.late, Some(Late::Removal(_)));
                mem::take(&mut entry.late)
            })
        };
        let save = match late {
            None => return Ok(()),
            Some(Late::Save(save)) => save,
            Some(Late::Removal(removal)) => {
                let removed = follow(removal, Late::Removal).await;
                // In one step, or it would count as on disk in between.
                let mut state = self.lock();
                match removed {
                    // It is still going until the entry has it back.
                    Err(late @ Unwritten::Late(_)) => return Err(late),
                    Ok(Ok(Removal::Gone)) | Err(Unwritten::Broken) => {
                        state.forget_save(id, account);
                    }
                    // What was saved last is still there, or somebody else changed it.
                    Ok(Ok(Removal::Kept { .. }) | Err(_)) => {}
                }
                if let Some(entry) = state.new_stories.find(id, account.as_ref()) {
                    entry.is_going = false;
                }
                return Ok(());
            }
        };
        let saved = match follow(save, Late::Save).await {
            Ok((Ok(saved), _)) => saved,
            Err(late @ Unwritten::Late(_)) => return Err(late),
            // Nothing was written.
            Ok((Err(_), _)) | Err(Unwritten::Broken) => return Ok(()),
        };
        let draft = {
            let mut state = self.lock();
            let Some(entry) = state.new_stories.find(id, account.as_ref()) else {
                return Ok(());
            };
            entry.draft = entry.draft.after(&saved);
            entry.is_kept = true;
            entry.draft.clone()
        };
        let Some(desk) = self.desk().filter(|_| saved.may_be_sent()) else {
            return Ok(());
        };
        // Nobody sent it after all.
        let refused = at_stage(&draft, DraftStage::Refused(SLOW_DISK.into()));
        if let (Ok(saved), _) = write(desk.store.clone(), refused.clone()).await? {
            let mut state = self.lock();
            state.replace_draft(id, account, refused.after(&saved));
        }
        Ok(())
    }
}

/// Saves a draft. A disk that hangs must not hold up the story for good.
async fn write(store: DraftStore, draft: Draft) -> Result<Written, Unwritten> {
    let save = spawn_blocking(move || {
        let saved = store.save(&draft);
        let is_copy = matches!(&saved, Ok(saved) if saved.copied.is_some());
        // The other one, which someone else wrote.
        let others = is_copy.then(|| store.all().ok()).flatten();
        (saved, others.map(|found| found.drafts).unwrap_or_default())
    });
    follow(save, Late::Save).await
}

async fn follow<T>(
    mut step: JoinHandle<T>,
    late: impl FnOnce(JoinHandle<T>) -> Late,
) -> Result<T, Unwritten> {
    match timeout(DISK_LIMIT, &mut step).await {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(_)) => Err(Unwritten::Broken),
        Err(_) => Err(Unwritten::Late(late(step))),
    }
}

impl State {
    /// The disk doesn't have this draft any more.
    fn forget_save(&mut self, id: Uuid, account: &Account) {
        if let Some(entry) = self.new_stories.find(id, account.as_ref()) {
            entry.draft = entry.draft.removed();
        }
    }

    /// Keeps a late step for the next one, which has to wait for it. Returns what to
    /// tell the user.
    pub(super) fn note_unwritten(
        &mut self,
        id: Uuid,
        account: &Account,
        unwritten: Unwritten,
    ) -> &'static str {
        match unwritten {
            Unwritten::Broken => REPORT,
            Unwritten::Late(late) => {
                if let Some(entry) = self.new_stories.find(id, account.as_ref()) {
                    entry.late = Some(late);
                    entry.is_going = false;
                }
                SLOW_DISK
            }
        }
    }

    fn replace_draft(&mut self, id: Uuid, account: &Account, draft: Draft) {
        if let Some(entry) = self.new_stories.find(id, account.as_ref()) {
            entry.draft = draft;
            entry.is_kept = true;
        }
    }

    /// Adds a draft that the disk has beside the others.
    pub(super) fn take_draft(&mut self, draft: Option<Draft>) {
        let is_new = |draft: &Draft| {
            let mut entries = self.new_stories.open.iter();
            entries.all(|entry| entry.draft.id != draft.id)
        };
        if let Some(draft) = draft.filter(is_new) {
            let entry = Entry {
                is_kept: true,
                ..Entry::new(draft, None)
            };
            self.new_stories.open.push(entry);
        }
    }

    /// Keeps the text of a draft that wasn't saved as it should be. Returns the ID
    /// of the draft that has it.
    fn take_failure(
        &mut self,
        id: Uuid,
        account: &Account,
        typed: Draft,
        error: DraftError,
    ) -> Uuid {
        match error {
            DraftError::Changed { other, kept } => {
                let now = kept.as_ref().or(other.as_ref()).map(|draft| draft.id);
                self.new_stories.remove(id);
                self.take_draft(kept.map(|draft| *draft));
                self.take_draft(other.map(|draft| *draft));
                now.unwrap_or(id)
            }
            _ => {
                self.replace_draft(id, account, typed);
                id
            }
        }
    }
}
