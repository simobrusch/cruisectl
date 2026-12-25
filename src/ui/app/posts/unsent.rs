//! The comments and the time that Jira doesn't have yet, or that others may see
//! than the user was told.

use std::collections::HashSet;

use uuid::Uuid;

use super::{App, Dialog, Effect, title};
use crate::domain::{PostRequest, PostStage, UnsentPost};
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
                Some(snapshot) if snapshot.is_cut => TOO_MUCH,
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
        // The first snapshot tells about all.
        let is_first = self.snapshots == 1;
        let is_open = |post: &&UnsentPost| {
            // The window before this one may have closed while the disk still wrote.
            let is_from_before = self.started.is_some_and(|started| post.since < started);
            let is_late = is_from_before && !self.posts.seen.contains(&post.id);
            // The user has just written the others.
            let is_left = matches!(
                post.stage,
                PostStage::Missing
                    | PostStage::Refused(_)
                    | PostStage::Unknown(_)
                    | PostStage::Arrived
            );
            is_first || is_late || is_left
        };
        let posts = self.snapshot.iter().flat_map(|s| &s.posts);
        let open: HashSet<_> = posts
            .filter(is_open)
            .map(|post| (post.id, post.stage == PostStage::Arrived))
            .collect();
        if !open.is_subset(&self.posts.told) {
            let to_check = open.iter().filter(|(_, is_to_check)| *is_to_check).count();
            let text = news(open.len() - to_check, to_check);
            let offer = Some(Target::Typed(":unsent"));
            self.messages.inform_with(&text, offer);
        }
        self.posts.told = open;
        let posts = self.snapshot.iter().flat_map(|s| &s.posts);
        self.posts.seen.extend(posts.map(|post| post.id));
    }
}

/// Counts those that Jira doesn't have, and those that it has for other readers.
fn news(unsent: usize, to_check: usize) -> String {
    let text = match (unsent, to_check) {
        (1, 0) => "1 comment or log entry isn't in Jira yet.".into(),
        (_, 0) => format!("{unsent} comments or log entries aren't in Jira yet."),
        (0, 1) => "Jira has your comment, but check who sees it.".into(),
        (0, _) => format!("Jira has {to_check} of your comments, but check who sees them."),
        // Longer sentences would be cut off at 80 columns.
        _ => format!("Not in Jira yet: {unsent}. In Jira, but check who sees it: {to_check}."),
    };
    format!("{text} See :unsent.")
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
