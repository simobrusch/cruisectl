//! Edits stories of Jira, from the first typed letter until Jira has the change.
//!
//! What was typed is on disk before Jira gets it, together with the story as it
//! was when the user began. After a lost answer, a look at the story tells what
//! became of the change. Only the user gets here: no agent has a way to it.

mod again;
mod desk;
mod keep;
mod notice;
mod open;
mod rest;
mod send;
mod settle;
mod undo;
mod words;

use std::sync::Arc;

use uuid::Uuid;

pub use self::desk::Edits;
use self::desk::{EditEntry, Words, note_of, rebased};
pub(super) use self::undo::Latest;
use self::words::field_name;
use super::Engine;
use super::create::{Account, Left, NO_DRAFTS, Typed, on_disk};
use super::text::SLOW_DISK;
use super::trouble::Source;
use crate::domain::{
    EditPart, KnownText, Notice, StoryAnswer, StoryForm, StoryPage, StoryRequest, TEXT,
};
use crate::story_draft::{EditState, EditedText, StoryEdit};

const GONE: &str = "This change isn't here any more. Jira has it, or it was thrown away. Close this \
                    and open the story again.";
const IS_SENT: &str = "This change is on its way to Jira. Try again in a moment.";
const CHANGED_ELSEWHERE: &str =
    "This change was changed in another window meanwhile, so it was not thrown away.";
const UNCLEAR_STAYS: &str = "It's unclear whether Jira has this change, so it stays here until that \
                             is known.";
const MAY_ARRIVE: &str = "Thrown away. Jira's answer to it got lost, so look at the story later: the \
                          change can still arrive, or has by now.";
/// Without it, nothing in the form says why the story still counts as changed. It
/// comes after other notes, so it has to fit into the last row of a small window.
const OLDER_MAY_ARRIVE: &str =
    "An older change can still arrive in Jira, or has by now. Look there first.";

impl Engine {
    /// Reads the edits from before.
    pub(super) async fn load_edits(&self) {
        let Some(desk) = self.desk() else {
            return;
        };
        let store = desk.edits.clone();
        let read = on_disk(move || store.all()).await;
        let (edits, problems) = read.unwrap_or_else(|why| (Vec::new(), vec![why]));
        self.change(|state| {
            state.trouble.add(Source::Edits, problems);
            let edits = edits
                .into_iter()
                .map(|edit| EditEntry::new(edit, Words::OnDisk));
            state.edits.open = edits.collect();
        });
    }

    /// Does what the user wants with a new story or with one that they edit.
    /// `client` can undo what it sends, and `account` is whose data they saw.
    pub async fn story(
        &self,
        client: Uuid,
        account: Account,
        request: StoryRequest,
    ) -> StoryAnswer {
        match Box::pin(self.edit(client, &account, &request)).await {
            Some(answer) => answer,
            None => Box::pin(self.new_story(account, request)).await,
        }
    }

    /// `None` if this is about a new story.
    async fn edit(
        &self,
        client: Uuid,
        account: &Account,
        request: &StoryRequest,
    ) -> Option<StoryAnswer> {
        let result = match request {
            StoryRequest::Edit { key } => self.open_edit(account, key).await,
            StoryRequest::Keep { id, typing, input } if typing.edits.is_some() => {
                Ok(self.keep_edit(account, *id, Typed { input, typing }).await)
            }
            StoryRequest::Send {
                id,
                typing,
                input,
                confirmed,
                ..
            } if typing.edits.is_some() => {
                let typed = Typed { input, typing };
                let sent = self.send_edit(client, account, *id, typed, *confirmed);
                Ok(Box::pin(sent).await)
            }
            StoryRequest::Shown { notice } => self.was_shown(account, *notice).await,
            StoryRequest::Drop {
                id, seen, texts, ..
            } if self.lock().edits.find(*id, account).is_some() => {
                self.drop_edit(account, *id, seen.as_deref(), texts).await
            }
            _ => return None,
        };
        Some(result.unwrap_or_else(StoryAnswer::Failed))
    }

    /// The new one is safe before the old one goes.
    async fn replace_edit(&self, old: &StoryEdit, new: &StoryEdit) -> Result<(), String> {
        let saved = self.save_edit(new).await;
        self.change(|state| {
            let mut entry = EditEntry::new(new.clone(), Words::after(&saved));
            let before = state.edits.find(old.id, &old.account);
            entry.has_left_text = before.is_some_and(|before| before.has_left_text);
            state.edits.open.push(entry);
            state.edits.remove(old.id);
        });
        saved?;
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, id) = (desk.edits.clone(), old.id);
        on_disk(move || store.remove(id)).await?
    }

    /// `seen` are the versions that a window with the form knows, and `texts` those
    /// of the editor that the user has read about.
    async fn drop_edit(
        &self,
        account: &Account,
        id: Uuid,
        seen: Option<&[Uuid]>,
        texts: &[KnownText],
    ) -> Result<StoryAnswer, String> {
        let turn = self.lock().edits.find(id, account).ok_or(GONE)?.turn();
        let _turn = turn.lock_owned().await;
        let edit = self
            .lock()
            .edits
            .find(id, account)
            .ok_or(GONE)?
            .edit
            .clone();
        if let EditState::Sent(_) = &edit.state {
            let is_sending = {
                let state = self.lock();
                let entry = state.edits.find(id, account);
                entry.is_some_and(|entry| entry.is_sending)
            };
            return Err(if is_sending { IS_SENT } else { UNCLEAR_STAYS }.into());
        }
        if seen.is_some_and(|seen| !seen.contains(&edit.version)) {
            return Err(CHANGED_ELSEWHERE.into());
        }
        // An editor can save a text at this very moment.
        let aside = loop {
            let left = self.left_for(|id| edit.is_from(id), &edit.input).await;
            if !left.is_known(texts) {
                return Ok(would_lose(&edit, seen, &left));
            }
            if let Some(aside) = self.set_aside(left.all()).await? {
                break aside;
            }
        };
        let dropped = self.end_dropped(&edit).await;
        self.end_aside(aside, dropped.is_ok()).await;
        dropped
    }

    async fn end_dropped(&self, edit: &StoryEdit) -> Result<StoryAnswer, String> {
        if let Some(notice) = &edit.to_show {
            return self.keep_notice(edit, notice).await;
        }
        self.remove_edit(edit).await?;
        let text = if edit.may_arrive { MAY_ARRIVE } else { "" };
        Ok(StoryAnswer::Done(text.into()))
    }

    /// The text of the user goes, and what a window has to show stays.
    async fn keep_notice(&self, edit: &StoryEdit, notice: &Notice) -> Result<StoryAnswer, String> {
        let text = if edit.may_arrive {
            format!("{MAY_ARRIVE}\n{}", notice.text)
        } else {
            notice.text.clone()
        };
        let notice = Notice::new(text);
        let left = StoryEdit {
            input: edit.story.input(),
            version: Uuid::new_v4(),
            state: EditState::Saved,
            to_show: Some(notice.clone()),
            may_arrive: false,
            ..edit.clone()
        };
        self.save_edit(&left).await?;
        self.change(|state| {
            if let Some(entry) = state.edits.find_mut(left.id, &left.account) {
                entry.edit = left;
                entry.has_left_text = false;
            }
        });
        Ok(StoryAnswer::Replaced(notice))
    }

    /// Jira has the change, or there is none. A text that is still in an editor stays
    /// for the next time: only the user throws one away.
    async fn end_edit(&self, edit: &StoryEdit) -> Result<(), String> {
        let has_left_text = {
            let state = self.lock();
            let entry = state.edits.find(edit.id, &edit.account);
            entry.is_some_and(|entry| entry.has_left_text)
        };
        let (key, id) = (&edit.story.key, &edit.story.id);
        if has_left_text && let Ok(story) = self.read_story(&edit.account, key, id).await {
            let next = StoryEdit {
                state: EditState::Writing,
                to_show: None,
                ..rebased(edit, story, &[])
            };
            return self.replace_edit(edit, &next).await;
        }
        self.remove_edit(edit).await?;
        // Without its story, the text becomes a draft.
        self.gather_texts().await;
        Ok(())
    }

    async fn save_edit(&self, edit: &StoryEdit) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, edit) = (desk.edits.clone(), edit.clone());
        let (id, account) = (edit.id, edit.account.clone());
        let is_late = {
            let state = self.lock();
            let entry = state.edits.find(id, &account);
            entry.is_some_and(EditEntry::is_only_in_memory)
        };
        let saved = on_disk(move || {
            store.save(&edit)?;
            // Those that it goes on with had to stay until now.
            for old in edit.was.iter().filter(|_| is_late) {
                store.remove(*old)?;
            }
            Ok(())
        });
        let saved = saved.await.unwrap_or_else(|_| Err(SLOW_DISK.into()));
        let is_more_left = {
            let mut state = self.lock();
            if let Some(entry) = state.edits.find_mut(id, &account) {
                entry.words = Words::after(&saved);
            }
            !state.edits.in_memory().is_empty()
        };
        if saved.is_err() {
            self.save_edits_again();
        } else if is_more_left {
            self.lock().edits.disk_works.notify_one();
        }
        saved
    }

    /// The caller has its turn.
    async fn remove_edit(&self, edit: &StoryEdit) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, gone) = (desk.edits.clone(), edit.clone());
        let removed = on_disk(move || store.remove_with_older(&gone)).await;
        if let Err(why) = removed.and_then(|removed| removed) {
            // A disk that hangs can still do it later.
            self.change(|state| {
                if let Some(entry) = state.edits.find_mut(edit.id, &edit.account) {
                    entry.words = Words::InMemory;
                }
            });
            self.save_edits_again();
            return Err(why);
        }
        self.change(|state| state.edits.remove(edit.id));
        Ok(())
    }
}

/// Names all texts of the editor that would go with this edit.
fn would_lose(edit: &StoryEdit, seen: Option<&[Uuid]>, left: &Left) -> StoryAnswer {
    let (id, story) = (edit.id, &edit.story);
    let name = |about: &EditedText| {
        let field = field_name(story, about.field.as_deref().unwrap_or(TEXT));
        format!("{}, {field}", story.key)
    };
    let texts = left.told(name).unwrap_or_default();
    let yes = StoryRequest::Drop {
        id,
        seen: Some(seen.map_or_else(|| vec![edit.version], <[Uuid]>::to_vec)),
        known: None,
        texts: left.lost(),
    };
    StoryAnswer::WouldLose {
        question: format!("{texts}\nThrow it away?"),
        yes: Box::new(yes),
    }
}

fn page(edit: &StoryEdit, mut notes: Vec<String>) -> StoryPage {
    let story = &edit.story;
    if edit.may_arrive {
        notes.push(OLDER_MAY_ARRIVE.into());
    }
    StoryPage {
        id: edit.id,
        version: edit.version,
        form: StoryForm {
            project: story.project.clone(),
            kinds: vec![story.kind.clone()],
            kind: story.kind.clone(),
            fields: story.fields.clone(),
            cannot: Vec::new(),
            text: None,
            has_estimate: story.has_estimate(),
        },
        input: edit.input.clone(),
        notes,
        found: None,
        edit: Some(EditPart {
            key: story.key.clone(),
            url: story.url.clone(),
            locked: story.locked.clone(),
            held_back: story.held_back(&edit.input),
            is_changed: edit.is_changed(),
            may_arrive: edit.may_arrive,
        }),
    }
}

/// Held by whoever saves or sends an edit.
type Turn = Arc<tokio::sync::Mutex<()>>;
