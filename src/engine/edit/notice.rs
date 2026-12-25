//! Texts of others that a change replaced. Each one stays on disk, with its edit,
//! until a window says that it has shown it.

use jiff::Timestamp;
use uuid::Uuid;

use super::desk::{EditEntry, Words};
use super::{Account, Engine};
use crate::domain::{Notice, OpenStory, StoryAnswer};
use crate::story_draft::{EditState, StoryEdit};

impl Engine {
    /// What an earlier try replaced of others, if the user hasn't seen it yet.
    pub(super) fn unseen(&self, edit: &StoryEdit) -> Option<StoryAnswer> {
        let shown = edit.to_show.clone()?;
        if edit.state == EditState::Saved {
            return Some(StoryAnswer::Replaced(shown));
        }
        Some(StoryAnswer::Partly {
            page: Box::new(self.page_of(&edit.account, edit.id)?),
            replaced: Some(shown),
        })
    }

    /// The next save of this edit has it too.
    pub(super) fn to_show(&self, edit: &StoryEdit, notice: Option<Notice>) {
        if let Some(entry) = self.lock().edits.find_mut(edit.id, &edit.account) {
            entry.edit.to_show = notice;
        }
    }

    /// Jira has all of the change. Only what a window has to show is left of it.
    pub(super) async fn saved_but(&self, edit: &StoryEdit, notice: Notice) -> StoryAnswer {
        self.to_show(edit, Some(notice.clone()));
        self.back_to_writing(&edit.account, edit.id, EditState::Saved)
            .await;
        StoryAnswer::Replaced(notice)
    }

    /// The same for an undo, which has no edit of its own.
    pub(super) async fn undone_but(&self, account: &Account, story: &OpenStory, notice: Notice) {
        let edit = StoryEdit {
            id: Uuid::new_v4(),
            was: Vec::new(),
            account: account.clone(),
            input: story.input(),
            story: story.clone(),
            version: Uuid::new_v4(),
            state: EditState::Saved,
            to_show: Some(notice),
            may_arrive: false,
            since: Timestamp::now(),
        };
        let saved = self.save_edit(&edit).await;
        if let Err(why) = &saved {
            tracing::warn!("what an undo replaced isn't on disk: {why}");
        }
        let entry = EditEntry::new(edit, Words::after(&saved));
        self.change(|state| state.edits.open.push(entry));
    }

    /// A window has shown it.
    pub(super) async fn was_shown(
        &self,
        account: &Account,
        notice: Uuid,
    ) -> Result<StoryAnswer, String> {
        let nothing = StoryAnswer::Done(String::new());
        // While it waits, another edit can take the place of this one.
        let (_turn, edit) = loop {
            let found = self.lock().edits.with_notice(account, notice);
            let Some((id, turn)) = found else {
                return Ok(nothing);
            };
            let turn = turn.lock_owned().await;
            let now = self.lock().edits.with_notice(account, notice);
            if now.is_none_or(|(now, _)| now != id) {
                continue;
            }
            let state = self.lock();
            if let Some(entry) = state.edits.find(id, account) {
                break (turn, entry.edit.clone());
            }
        };
        if edit.state == EditState::Saved {
            self.end_edit(&edit).await?;
            return Ok(nothing);
        }
        self.to_show(&edit, None);
        let edit = StoryEdit {
            to_show: None,
            ..edit
        };
        self.save_edit(&edit).await?;
        self.change(|_| {});
        Ok(nothing)
    }
}
