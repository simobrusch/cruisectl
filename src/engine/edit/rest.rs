//! What stays of a change that Jira has in part.

use uuid::Uuid;

use super::{Account, Engine, note_of, page, rebased};
use crate::domain::{Notice, StoryAnswer, StoryPage};
use crate::story_draft::{EditState, StoryEdit};

impl Engine {
    /// Jira didn't take all. The form goes on with the story as it is now, so that
    /// what others wrote is in it too, and with these fields as the user left them.
    pub(super) async fn keep_the_rest(
        &self,
        edit: &StoryEdit,
        fields: &[String],
        whys: Vec<String>,
        replaced: Option<Notice>,
    ) -> StoryAnswer {
        let state = EditState::NotSaved(whys.join(" "));
        let story = self
            .read_story(&edit.account, &edit.story.key, &edit.story.id)
            .await;
        let (left, problem) = match story {
            Ok(story) => {
                let left = rebased(edit, story, fields);
                let left = StoryEdit {
                    state,
                    to_show: replaced.clone(),
                    ..left
                };
                let problem = self.replace_edit(edit, &left).await.err();
                (left, problem)
            }
            // With the old base, the next save finds what is there already.
            Err(_) => {
                let left = StoryEdit {
                    state: state.clone(),
                    to_show: replaced.clone(),
                    ..edit.clone()
                };
                self.to_show(edit, replaced.clone());
                self.back_to_writing(&edit.account, edit.id, state).await;
                (left, None)
            }
        };
        let notes = problem.into_iter().chain(whys).collect();
        StoryAnswer::Partly {
            page: Box::new(page(&left, notes)),
            replaced,
        }
    }

    /// The page of an edit whose window goes on with it.
    pub(super) fn page_of(&self, account: &Account, id: Uuid) -> Option<StoryPage> {
        let state = self.lock();
        let edit = &state.edits.find(id, account)?.edit;
        Some(page(edit, note_of(edit).into_iter().collect()))
    }
}
