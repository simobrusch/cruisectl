//! Saves drafts, so that no typed word gets lost.

use std::mem;

use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::timeout;
use uuid::Uuid;

use super::claim::{Claimed, STALE, Typed};
use super::desk::{DISK_LIMIT, Entry, at_stage, remarks};
use super::{Account, Engine, GONE, IS_SENT, State};
use crate::domain::StoryAnswer;
use crate::engine::text::{REPORT, SLOW_DISK};
use crate::story_draft::{Draft, DraftError, DraftStage, DraftStore, Saved};

/// What a save did: the new state of the draft, or why it wasn't saved and the
/// draft that has the text now.
pub(super) type Kept = Result<(Draft, Saved), (Uuid, String)>;

/// What the disk says about a save, and what else is there if the draft became
/// another one.
pub(super) type Written = (Result<Saved, DraftError>, Vec<Draft>);

/// Why there is no word from the disk yet.
pub(super) enum Unwritten {
    Late(JoinHandle<Written>),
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
        let is_settled = self.settle_late_save(account, id).await;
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

    /// Waits for a save that took too long, and takes what it did. Without this,
    /// the draft on disk would look like that of another window.
    pub(super) async fn settle_late_save(
        &self,
        account: &Account,
        id: Uuid,
    ) -> Result<(), Unwritten> {
        let late = {
            let mut state = self.lock();
            let entry = state.new_stories.find(id, account.as_ref());
            entry.and_then(|entry| mem::take(&mut entry.late))
        };
        let Some(late) = late else {
            return Ok(());
        };
        let saved = match follow(late).await {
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
    follow(spawn_blocking(move || {
        let saved = store.save(&draft);
        let is_copy = matches!(&saved, Ok(saved) if saved.copied.is_some());
        // The other one, which someone else wrote.
        let others = is_copy.then(|| store.all().ok()).flatten();
        (saved, others.map(|found| found.drafts).unwrap_or_default())
    }))
    .await
}

async fn follow(mut save: JoinHandle<Written>) -> Result<Written, Unwritten> {
    match timeout(DISK_LIMIT, &mut save).await {
        Ok(Ok(written)) => Ok(written),
        Ok(Err(_)) => Err(Unwritten::Broken),
        Err(_) => Err(Unwritten::Late(save)),
    }
}

impl State {
    /// Returns what to tell the user.
    fn note_unwritten(
        &mut self,
        id: Uuid,
        account: &Account,
        unwritten: Unwritten,
    ) -> &'static str {
        match unwritten {
            Unwritten::Broken => REPORT,
            Unwritten::Late(save) => {
                if let Some(entry) = self.new_stories.find(id, account.as_ref()) {
                    entry.late = Some(save);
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
