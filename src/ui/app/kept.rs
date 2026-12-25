//! What a closed form says about its text. That it's kept is only said once the
//! disk has it.

use uuid::Uuid;

use super::App;
use super::new_story::Asked;
use crate::domain::{EditStage, JiraAccount, PostStage, Snapshot, StoryKey, UnsavedStage};

const SAVING: &str = "Saving...";
/// Here, neither `:unsent` nor the board show it.
const ELSEWHERE: &str = "Kept as a draft, in its own account.";
const UNKNOWN: &str = "It's unclear whether your last words were saved. Look at the draft again.";
/// What another window did with a draft.
pub(super) const GONE: &str = "This isn't here any more. Jira has it, or it was thrown away.";

/// Where the text of a draft is. The engine shows a draft before it answers a
/// save, so its last snapshot knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    OnDisk,
    /// It goes with the engine if it isn't saved again.
    InMemory,
    /// Another window sends it.
    OnItsWay,
    InJira,
    Gone,
    /// It can be there although it isn't shown.
    Unknown,
}

impl Rest {
    /// Whether the engine has to save it, or to say what became of it. A draft
    /// that is gone would come back.
    pub fn needs_save(self) -> bool {
        matches!(self, Self::InMemory | Self::Unknown)
    }
}

impl App {
    /// The snapshot, if it shows all that this account has.
    pub(super) fn all_of(&self, account: Option<&JiraAccount>) -> Option<&Snapshot> {
        let snapshot = self.snapshot.as_ref().filter(|s| !s.is_cut);
        snapshot.filter(|s| s.account.as_ref() == account)
    }

    /// Where a comment or a log entry is.
    pub(super) fn rest_of_post(&self, account: Option<&JiraAccount>, id: Uuid) -> Rest {
        let Some(snapshot) = self.all_of(account) else {
            return Rest::Unknown;
        };
        match snapshot.posts.iter().find(|post| post.id == id) {
            None => Rest::Gone,
            Some(post) if post.stage == PostStage::Sending => Rest::OnItsWay,
            Some(post) if post.stage == PostStage::Arrived => Rest::InJira,
            Some(post) if post.is_on_disk => Rest::OnDisk,
            Some(_) => Rest::InMemory,
        }
    }

    /// The same for a new story.
    pub(super) fn rest_of_story(&self, account: Option<&JiraAccount>, id: Uuid) -> Rest {
        let Some(snapshot) = self.all_of(account) else {
            return Rest::Unknown;
        };
        match snapshot.unsaved.iter().find(|story| story.id == id) {
            None => Rest::Gone,
            Some(story) => match story.stage {
                UnsavedStage::Saving => Rest::OnItsWay,
                UnsavedStage::Created(_) => Rest::InJira,
                _ if story.is_on_disk => Rest::OnDisk,
                _ => Rest::InMemory,
            },
        }
    }

    /// The same for a change of this story. A story has one sign for all its
    /// changes, and none if they leave it as it is.
    pub(super) fn rest_of_edit(&self, account: Option<&JiraAccount>, key: &StoryKey) -> Rest {
        let Some(snapshot) = self.all_of(account) else {
            return Rest::Unknown;
        };
        match snapshot.edits.iter().find(|edit| edit.key == *key) {
            None => Rest::Gone,
            Some(edit) if edit.stage == EditStage::Saving => Rest::OnItsWay,
            Some(edit) if edit.is_on_disk => Rest::OnDisk,
            Some(_) => Rest::InMemory,
        }
    }

    /// What to say as long as the engine saves the text of a closed form. `later`
    /// gets the words for then.
    pub(super) fn wait_for_save(kept: String, later: &mut Option<String>) -> String {
        *later = Some(kept);
        SAVING.into()
    }

    /// The engine has saved the text of a closed form, but maybe not as the user
    /// thinks: `moved` says why.
    pub(super) fn say_kept(&mut self, kept: Option<&str>, moved: Option<&str>, is_foreign: bool) {
        if let Some(why) = moved {
            self.end_saving();
            self.messages.fail(why);
        } else if let Some(kept) = kept.filter(|_| !self.is_saving()) {
            let text = if is_foreign { ELSEWHERE } else { kept };
            self.messages.go_on(SAVING, text);
        }
    }

    /// Whether the engine still saves the text of another closed form.
    fn is_saving(&self) -> bool {
        self.asked.iter().any(Asked::is_saving) || self.posts.is_saving()
    }

    /// Something else became of the text of a closed form.
    pub(super) fn end_saving(&mut self) {
        if !self.is_saving() {
            self.messages.take_back(SAVING);
        }
    }

    /// The engine ended before it said whether it saved the text.
    pub(super) fn say_unknown_save(&mut self) {
        self.messages.take_back(SAVING);
        self.messages.fail(UNKNOWN);
    }
}
