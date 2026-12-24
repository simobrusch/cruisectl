//! Edits stories of Jira, from the first typed letter until Jira has the change.
//!
//! What was typed is on disk before Jira gets it, together with the story as it
//! was when the user began. After a lost answer, a look at the story tells what
//! became of the change. Only the user gets here: no agent has a way to it.

mod desk;
mod keep;
mod open;
mod rest;
mod send;
mod settle;
mod undo;
mod words;

use std::sync::Arc;

use uuid::Uuid;

pub use self::desk::Edits;
use self::desk::{EditEntry, note_of, rebased};
pub(super) use self::undo::Latest;
use super::Engine;
use super::create::{Account, NO_DRAFTS, Typed, on_disk};
use super::text::SLOW_DISK;
use super::trouble::Source;
use crate::domain::{EditPart, StoryAnswer, StoryForm, StoryPage, StoryRequest};
use crate::story_draft::{EditState, StoryEdit};

const GONE: &str = "This change isn't here any more. Jira has it, or it was thrown away. Close this \
                    and open the story again.";
const IS_SENT: &str = "This change is on its way to Jira. Try again in a moment.";
const CHANGED_ELSEWHERE: &str =
    "This change was changed in another window meanwhile, so it was not thrown away.";
const UNCLEAR_STAYS: &str = "It's unclear whether Jira has this change, so it stays here until that \
                             is known.";
const MAY_ARRIVE: &str = "Thrown away. Jira's answer to it got lost, so look at the story later: the \
                          change can still arrive.";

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
            let edits = edits.into_iter().map(EditEntry::new);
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
            StoryRequest::Drop {
                id,
                seen,
                confirmed,
            } if self.lock().edits.find(*id, account).is_some() => {
                self.drop_edit(account, *id, seen.as_deref(), *confirmed)
                    .await
            }
            _ => return None,
        };
        Some(result.unwrap_or_else(StoryAnswer::Failed))
    }

    /// The new one is safe before the old one goes.
    async fn replace_edit(&self, old: &StoryEdit, new: &StoryEdit) -> Result<(), String> {
        let saved = self.save_edit(new).await;
        self.change(|state| {
            let mut entry = EditEntry::new(new.clone());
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

    /// `seen` are the versions that a window with the form knows.
    async fn drop_edit(
        &self,
        account: &Account,
        id: Uuid,
        seen: Option<&[Uuid]>,
        confirmed: bool,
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
        let found = self.found_in(|id| edit.is_from(id), &edit.input);
        if !confirmed && let Some(found) = found.await {
            let start = found.start();
            return Ok(StoryAnswer::NeedsConfirmation(format!(
                "This text was still in your editor and goes with it:\n{start}\nThrow it away?"
            )));
        }
        self.remove_edit(id).await?;
        for id in edit.was.iter().chain([&id]) {
            self.drop_texts(*id).await;
        }
        let may_arrive = matches!(edit.state, EditState::NotFound(_));
        if let Some(shown) = &edit.to_show {
            let text = words::has_change(&edit.story, shown);
            return Ok(StoryAnswer::Replaced(text));
        }
        let text = if may_arrive { MAY_ARRIVE } else { "" };
        Ok(StoryAnswer::Done(text.into()))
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
        self.remove_edit(edit.id).await?;
        // Without its story, the text becomes a draft.
        self.gather_texts().await;
        Ok(())
    }

    async fn save_edit(&self, edit: &StoryEdit) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, edit) = (desk.edits.clone(), edit.clone());
        match on_disk(move || store.save(&edit)).await {
            Ok(saved) => saved,
            Err(_) => Err(SLOW_DISK.into()),
        }
    }

    /// The caller has its turn.
    async fn remove_edit(&self, id: Uuid) -> Result<(), String> {
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let store = desk.edits.clone();
        on_disk(move || store.remove(id)).await??;
        self.change(|state| state.edits.remove(id));
        Ok(())
    }
}

fn page(edit: &StoryEdit, notes: Vec<String>) -> StoryPage {
    let story = &edit.story;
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
        }),
    }
}

/// Held by whoever saves or sends an edit.
type Turn = Arc<tokio::sync::Mutex<()>>;
