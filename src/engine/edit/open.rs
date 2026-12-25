//! Opens a story to edit, with what is left of an earlier try.

use jiff::Timestamp;
use uuid::Uuid;

use super::desk::{EditEntry, Words, merged};
use super::{Account, Engine, NO_DRAFTS, note_of, page};
use crate::domain::{IssueId, OpenStory, StoryAnswer, StoryKey, StoryPage};
use crate::ports::PortError;
use crate::story_draft::{EditState, StoryEdit};

const ON_ITS_WAY: &str = "This change is on its way to Jira.";
const STILL_UNCLEAR: &str = "Jira's answer to this change got lost, and it can't be asked right now. \
                             So it's unclear whether the change was saved.";

impl Engine {
    pub(super) async fn open_edit(
        &self,
        account: &Account,
        key: &StoryKey,
    ) -> Result<StoryAnswer, String> {
        if self.desk().is_none() {
            return Err(NO_DRAFTS.into());
        }
        // A text that a closed window left may belong to an edit.
        self.gather_texts().await;
        let mut before = self.edit_before(account, key).await;
        if let Some(edit) = before.as_ref().filter(|edit| is_sent(edit)) {
            if let Some(page) = self.unclear_page(account, edit.id).await {
                return Ok(StoryAnswer::Page(Box::new(page)));
            }
            before = self.edit_before(account, key).await;
        }
        if let Some(edit) = before.as_ref().filter(|edit| edit.to_show.is_some()) {
            // The window may have said right before this that it has shown it.
            self.wait_for_turn(account, edit.id).await;
            before = self.edit_before(account, key).await;
        }
        if let Some(edit) = &before
            && let (EditState::Saved, Some(shown)) = (&edit.state, &edit.to_show)
        {
            return Ok(StoryAnswer::Replaced(shown.clone()));
        }
        let story = match &before {
            Some(edit) => self.read_story(account, key, &edit.story.id).await,
            None => self.fresh_story(account, key).await,
        };
        let (edit, notes) = match before {
            Some(before) => self.reopened(account, before.id, story).await?,
            None => self.opened(account, story).await?,
        };
        let page = self.page_with_left(&edit, notes).await;
        let page = Box::new(page);
        Ok(match edit.to_show {
            None => StoryAnswer::Page(page),
            replaced => StoryAnswer::Partly { page, replaced },
        })
    }

    /// Until all that was asked about this edit before is done.
    async fn wait_for_turn(&self, account: &Account, id: Uuid) {
        let turn = self.lock().edits.find(id, account).map(EditEntry::turn);
        if let Some(turn) = turn {
            drop(turn.lock_owned().await);
        }
    }

    async fn page_with_left(&self, edit: &StoryEdit, notes: Vec<String>) -> StoryPage {
        let found = self.found_in(|id| edit.is_from(id), &edit.input).await;
        if let Some(entry) = self.lock().edits.find_mut(edit.id, &edit.account) {
            entry.has_left_text = found.is_some();
        }
        StoryPage {
            found,
            ..page(edit, notes)
        }
    }

    /// What the user did with this story before. The board knows the story behind a
    /// key, and Jira does too if the story is on no board. A story that moved to
    /// another project has another key now.
    async fn edit_before(&self, account: &Account, key: &StoryKey) -> Option<StoryEdit> {
        let known = {
            let state = self.lock();
            let mut stories = state.board.stories.iter();
            let story = stories.find(|story| story.key == *key);
            let story = story.map(|story| story.id.clone());
            story.or_else(|| state.edits.story_of(key, account))
        };
        let id = match known {
            Some(id) => id,
            None => self.fresh_story(account, key).await.ok()?.id,
        };
        let state = self.lock();
        let entry = state.edits.unsaved(&id, account)?;
        Some(entry.edit.clone())
    }

    async fn opened(
        &self,
        account: &Account,
        story: Result<OpenStory, PortError>,
    ) -> Result<(StoryEdit, Vec<String>), String> {
        let edit = new_edit(account, story.map_err(|error| error.to_string())?);
        let saved = self.save_edit(&edit).await;
        let entry = EditEntry::new(edit.clone(), Words::after(&saved));
        self.lock().edits.open.push(entry);
        Ok((edit, saved.err().into_iter().collect()))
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

    /// The page of an edit whose answer got lost, as long as nobody knows more. The
    /// user can read their text, and what they type is a change of its own.
    async fn unclear_page(&self, account: &Account, id: Uuid) -> Option<StoryPage> {
        let is_sending = {
            let state = self.lock();
            state.edits.find(id, account)?.is_sending
        };
        if !is_sending {
            self.look_at_edit(account, id).await;
        }
        let state = self.lock();
        let entry = state.edits.find(id, account)?;
        let note = if entry.is_sending {
            ON_ITS_WAY
        } else {
            STILL_UNCLEAR
        };
        let page = page(&entry.edit, vec![note.into()]);
        entry.is_unclear().then_some(page)
    }

    async fn fresh_story(&self, account: &Account, key: &StoryKey) -> Result<OpenStory, PortError> {
        let key = key.clone();
        self.ask_jira(account, async move |jira| jira.open_story(&key).await)
            .await
    }

    /// The same story as it is now, whatever has its key.
    pub(super) async fn read_story(
        &self,
        account: &Account,
        key: &StoryKey,
        id: &IssueId,
    ) -> Result<OpenStory, PortError> {
        let now = self.fresh_story(account, key).await?;
        if now.id == *id {
            return Ok(now);
        }
        let why = format!("{key} is another story in Jira now.");
        Err(PortError::Refused(why))
    }
}

fn is_sent(edit: &StoryEdit) -> bool {
    matches!(edit.state, EditState::Sent(_))
}

fn new_edit(account: &Account, story: OpenStory) -> StoryEdit {
    StoryEdit {
        id: Uuid::new_v4(),
        was: Vec::new(),
        account: account.clone(),
        input: story.input(),
        story,
        version: Uuid::new_v4(),
        state: EditState::Writing,
        to_show: None,
        may_arrive: false,
        since: Timestamp::now(),
    }
}
