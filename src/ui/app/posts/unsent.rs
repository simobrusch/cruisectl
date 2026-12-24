//! The comments and the time that Jira doesn't have yet.

use uuid::Uuid;

use super::{App, Dialog, Effect, title};
use crate::domain::{PostRequest, PostStage, Snapshot, UnsentPost};
use crate::ui::app::menu::Menu;
use crate::ui::hits::Target;
use crate::ui::text::clean;

const NONE: &str = "Jira has all your comments.";
const TOO_MUCH: &str = "It's not known whether Jira has all your comments: there is too much data \
                        to show.";
const NO_DATA: &str = "It's not known yet whether Jira has all your comments.";

impl App {
    /// Lists them all, also those of stories that no screen shows any more.
    pub(in crate::ui::app) fn show_unsent(&mut self) {
        let posts = self.snapshot.iter().flat_map(|s| &s.posts);
        let entries: Vec<_> = posts.map(|x| (label(x), Target::Post(x.id))).collect();
        let posts = self.snapshot.iter().flat_map(|s| &s.posts);
        let menu = Menu::new(heading(posts), entries, self.subject());
        if menu.is_none() {
            self.messages.inform(match &self.snapshot {
                Some(snapshot) if snapshot.is_bare => TOO_MUCH,
                Some(_) => NONE,
                None => NO_DATA,
            });
        }
        self.dialogs.extend(menu.map(Dialog::Menu));
    }

    /// Goes on with one of them.
    pub(in crate::ui::app) fn open_unsent(&mut self, id: Uuid) -> Vec<Effect> {
        let mut posts = self.snapshot.iter().flat_map(|s| &s.posts);
        let Some(post) = posts.find(|post| post.id == id).cloned() else {
            self.say_changed();
            return Vec::new();
        };
        if post.stage == PostStage::Sending {
            self.messages.inform("This is on its way to Jira.");
            return Vec::new();
        }
        let heading = title(&post.key.0, &post.kind);
        self.open_post(PostRequest::Open { id }, &heading)
    }

    /// The unsent one in the row with the cursor.
    pub(in crate::ui::app) fn unsent_at_cursor(&self) -> Option<Uuid> {
        self.detail.as_ref()?.unsent(self.snapshot.as_ref()?)
    }

    /// Says once that there are some, also after a new start.
    pub(in crate::ui::app) fn tell_unsent(&mut self) {
        let is_open = |post: &&UnsentPost| {
            // The user has just written these.
            matches!(
                post.stage,
                PostStage::Missing
                    | PostStage::Refused(_)
                    | PostStage::Unknown(_)
                    | PostStage::Arrived
            )
        };
        let count = |s: &Snapshot| match self.posts.told {
            // The first snapshot tells about all.
            0 if self.snapshots == 1 => s.posts.len(),
            _ => s.posts.iter().filter(is_open).count(),
        };
        let count = self.snapshot.as_ref().map_or(0, count);
        if count > self.posts.told {
            let mut posts = self.snapshot.iter().flat_map(|s| &s.posts);
            let is_to_check = posts.any(|x| x.stage == PostStage::Arrived);
            let text = match count {
                _ if is_to_check => {
                    "Jira has your comment, but check who sees it. See :unsent.".to_string()
                }
                1 => "1 comment or log entry isn't in Jira yet. See :unsent.".to_string(),
                _ => format!("{count} comments or log entries aren't in Jira yet. See :unsent."),
            };
            let offer = Some(Target::Typed(":unsent"));
            self.messages.inform_with(&text, offer);
        }
        self.posts.told = count;
    }
}

/// What a list with these is.
pub(in crate::ui) fn heading<'a>(mut posts: impl Iterator<Item = &'a UnsentPost>) -> &'static str {
    if posts.any(|post| post.stage == PostStage::Arrived) {
        "Not sent yet, or to check"
    } else {
        "Not sent yet"
    }
}

/// Such as `Comment on PAY-142: Done. (on its way)`.
fn label(post: &UnsentPost) -> String {
    let start = clean(&post.start);
    let title = title(&post.key.0, &post.kind);
    match stage(&post.stage) {
        Some(stage) => format!("{title} ({stage}): {start}"),
        None => format!("{title}: {start}"),
    }
}

pub(in crate::ui) fn stage(stage: &PostStage) -> Option<&'static str> {
    match stage {
        PostStage::Writing => None,
        PostStage::Sending => Some("on its way"),
        PostStage::Unclear => Some("looking for it in Jira"),
        PostStage::Unknown(_) => Some("unclear whether Jira has it"),
        PostStage::Missing => Some("probably not sent"),
        PostStage::Refused(_) => Some("Jira refused it"),
        PostStage::Arrived => Some("check who sees it"),
    }
}
