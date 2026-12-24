//! Edits stories of Jira, from the first typed letter until Jira has the change.
//!
//! What was typed is on disk before Jira gets it, together with the story as it
//! was when the user began. After a lost answer, a look at the story tells what
//! became of the change. Only the user gets here: no agent has a way to it.

mod desk;
mod keep;
mod send;
mod settle;
mod undo;
mod words;

use std::sync::Arc;

use jiff::Timestamp;
use uuid::Uuid;

pub use self::desk::Edits;
use self::desk::{EditEntry, merged, note_of};
pub(super) use self::undo::Latest;
use super::Engine;
use super::create::{Account, NO_DRAFTS, Typed, on_disk};
use super::text::SLOW_DISK;
use super::trouble::Source;
use crate::domain::{
    EditPart, OpenStory, StoryAnswer, StoryForm, StoryKey, StoryPage, StoryRequest,
};
use crate::ports::PortError;
use crate::story_draft::{EditState, StoryEdit};

const GONE: &str = "This change isn't here any more. Jira has it, or it was thrown away. Close this \
                    and open the story again.";
const IS_SENT: &str = "This change is on its way to Jira. Try again in a moment.";
const CHANGED_ELSEWHERE: &str =
    "This change was changed in another window meanwhile, so it was not thrown away.";
const STILL_UNCLEAR: &str =
    "Jira's answer to your last change got lost, and it can't be asked right now.";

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

    async fn open_edit(&self, account: &Account, key: &StoryKey) -> Result<StoryAnswer, String> {
        if self.desk().is_none() {
            return Err(NO_DRAFTS.into());
        }
        // A text that a closed window left may belong to an edit.
        self.gather_texts().await;
        let before = self.lock().edits.unsaved(key, account);
        if let Some(before) = &before
            && self.is_still_unclear(account, before).await?
        {
            return Err(STILL_UNCLEAR.into());
        }
        let story = self.read_story(account, key).await;
        let (edit, notes) = match before {
            Some(before) => self.reopened(account, before.id, story).await?,
            None => self.opened(account, story).await?,
        };
        let found = self.found_in(edit.id, &edit.input).await;
        Ok(StoryAnswer::Page(Box::new(StoryPage {
            found,
            ..page(&edit, notes)
        })))
    }

    async fn opened(
        &self,
        account: &Account,
        story: Result<OpenStory, PortError>,
    ) -> Result<(StoryEdit, Vec<String>), String> {
        let edit = new_edit(account, story.map_err(|error| error.to_string())?);
        let problem = self.save_edit(&edit).await.err();
        let entry = EditEntry::new(edit.clone());
        self.lock().edits.open.push(entry);
        Ok((edit, problem.into_iter().collect()))
    }

    /// Goes on with an edit from before. What others changed in other fields
    /// since is shown.
    async fn reopened(
        &self,
        account: &Account,
        id: Uuid,
        story: Result<OpenStory, PortError>,
    ) -> Result<(StoryEdit, Vec<String>), String> {
        let turn = self.lock().edits.find(id, account).map(EditEntry::turn);
        let guard = match turn {
            Some(turn) => Some(turn.lock_owned().await),
            None => None,
        };
        let before = self.lock().edits.find(id, account).map(|x| x.edit.clone());
        // A look, or another window, has settled it.
        let Some(before) = before else {
            return self.opened(account, story).await;
        };
        let refused = note_of(&before);
        let (edit, notes) = match story {
            Ok(story) => merged(&before, story),
            // The user's text is worth more than the newest version.
            Err(why) => {
                let note = format!("cruisectl doesn't know what the story has now: {why}");
                (before.clone(), vec![note])
            }
        };
        let problem = if edit.id == before.id {
            None
        } else {
            self.replace_edit(&before, &edit).await.err()
        };
        drop(guard);
        let notes = problem.into_iter().chain(refused).chain(notes);
        Ok((edit, notes.collect()))
    }

    /// The new one is safe before the old one goes.
    async fn replace_edit(&self, old: &StoryEdit, new: &StoryEdit) -> Result<(), String> {
        let saved = self.save_edit(new).await;
        self.change(|state| {
            state.edits.open.push(EditEntry::new(new.clone()));
            state.edits.remove(old.id);
        });
        saved?;
        let desk = self.desk().ok_or(NO_DRAFTS)?;
        let (store, id) = (desk.edits.clone(), old.id);
        on_disk(move || store.remove(id)).await?
    }

    /// Settles an edit whose answer got lost, if that is possible now.
    async fn is_still_unclear(&self, account: &Account, edit: &StoryEdit) -> Result<bool, String> {
        if !matches!(edit.state, EditState::Sent(_)) {
            return Ok(false);
        }
        let entry = self.lock().edits.is_sending(edit.id);
        if entry {
            return Err(IS_SENT.into());
        }
        self.look_at_edit(account, edit.id).await;
        let state = self.lock();
        let entry = state.edits.find(edit.id, account);
        Ok(entry.is_some_and(|entry| matches!(entry.edit.state, EditState::Sent(_))))
    }

    async fn read_story(&self, account: &Account, key: &StoryKey) -> Result<OpenStory, PortError> {
        let key = key.clone();
        self.ask_jira(account, async move |jira| jira.open_story(&key).await)
            .await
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
        if matches!(edit.state, EditState::Sent(_)) {
            return Err(IS_SENT.into());
        }
        if seen.is_some_and(|seen| !seen.contains(&edit.version)) {
            return Err(CHANGED_ELSEWHERE.into());
        }
        if !confirmed && let Some(found) = self.found_in(id, &edit.input).await {
            let start = found.start();
            return Ok(StoryAnswer::NeedsConfirmation(format!(
                "This text was still in your editor and goes with it:\n{start}\nThrow it away?"
            )));
        }
        self.remove_edit(id).await?;
        Ok(StoryAnswer::Done(String::new()))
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
        self.drop_texts(id).await;
        Ok(())
    }
}

fn new_edit(account: &Account, story: OpenStory) -> StoryEdit {
    StoryEdit {
        id: Uuid::new_v4(),
        account: account.clone(),
        input: story.input(),
        story,
        version: Uuid::new_v4(),
        state: EditState::Writing,
        since: Timestamp::now(),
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
            is_changed: edit.is_changed(),
        }),
    }
}

/// Held by whoever saves or sends an edit.
type Turn = Arc<tokio::sync::Mutex<()>>;
