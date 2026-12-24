//! What stays of a change that Jira has, or has in part: fields that it didn't
//! take, and texts of others that the user has to see.

use uuid::Uuid;

use super::words::has_change;
use super::{Account, Engine, note_of, page, rebased};
use crate::domain::{StoryAnswer, StoryPage};
use crate::story_draft::{EditState, StoryEdit};

impl Engine {
    /// What an earlier try replaced of others, if the user hasn't seen it yet.
    pub(super) async fn unseen(&self, edit: &StoryEdit) -> Option<StoryAnswer> {
        let shown = edit.to_show.clone()?;
        let answer = if edit.state == EditState::Saved {
            let text = format!("{} is saved. But {shown}", edit.story.key);
            StoryAnswer::Replaced(text)
        } else {
            StoryAnswer::Partly {
                page: Box::new(self.page_of(&edit.account, edit.id)?),
                replaced: Some(has_change(&edit.story, &shown)),
            }
        };
        Some(self.told(edit, answer).await)
    }

    /// Jira didn't take all. The form goes on with the story as it is now, so that
    /// what others wrote is in it too, and with these fields as the user left them.
    pub(super) async fn keep_the_rest(
        &self,
        edit: &StoryEdit,
        fields: &[String],
        whys: Vec<String>,
        replaced: Option<String>,
    ) -> StoryAnswer {
        let state = EditState::NotSaved(whys.join(" "));
        let story = self
            .read_story(&edit.account, &edit.story.key, &edit.story.id)
            .await;
        let (left, problem) = match story {
            Ok(story) => {
                let left = rebased(edit, story, fields);
                let left = StoryEdit { state, ..left };
                let problem = self.replace_edit(edit, &left).await.err();
                (left, problem)
            }
            // With the old base, the next save finds what is there already.
            Err(_) => {
                let left = StoryEdit {
                    state: state.clone(),
                    ..edit.clone()
                };
                self.back_to_writing(&edit.account, edit.id, state).await;
                (left, None)
            }
        };
        let notes = problem.into_iter().chain(whys).collect();
        let replaced = replaced.map(|shown| has_change(&edit.story, &shown));
        StoryAnswer::Partly {
            page: Box::new(page(&left, notes)),
            replaced,
        }
    }

    /// The window gets this answer, so what it shows needn't wait for the user any
    /// more.
    pub(super) async fn told(&self, edit: &StoryEdit, answer: StoryAnswer) -> StoryAnswer {
        match &answer {
            StoryAnswer::Replaced(_) => {
                if let Err(why) = self.end_edit(edit).await {
                    tracing::warn!("a saved edit stays on disk: {why}");
                }
            }
            StoryAnswer::Partly { .. } => self.was_shown(&edit.account, edit.id).await,
            _ => {}
        }
        answer
    }

    pub(super) async fn was_shown(&self, account: &Account, id: Uuid) {
        let edit = {
            let mut state = self.lock();
            let entry = state.edits.find_mut(id, account);
            entry.and_then(|entry| {
                entry.edit.to_show.take()?;
                Some(entry.edit.clone())
            })
        };
        if let Some(edit) = edit {
            if let Err(why) = self.save_edit(&edit).await {
                // It is shown once more then.
                tracing::warn!("could not save the state of an edit: {why}");
            }
            self.change(|_| {});
        }
    }

    /// The page of an edit whose window goes on with it.
    pub(super) fn page_of(&self, account: &Account, id: Uuid) -> Option<StoryPage> {
        let state = self.lock();
        let edit = &state.edits.find(id, account)?.edit;
        Some(page(edit, note_of(edit).into_iter().collect()))
    }
}
