//! The way from one story to the next through links, and back again.

use super::App;
use crate::domain::{ItemRef, StoryKey};
use crate::ui::screens::detail::Detail;

const MOST_STEPS: usize = 20;

impl App {
    /// Opens a story that the open one names. `false` if it is not here.
    pub(super) fn open_linked(&mut self, key: &StoryKey) -> bool {
        let snapshot = self.snapshot.as_ref();
        let is_here = snapshot.is_some_and(|s| s.stories.iter().any(|story| story.key == *key));
        is_here && self.open_item(&ItemRef::Story(key.clone()))
    }

    /// Opens this on top of what is open. `false` if it is not here.
    pub(super) fn open_item(&mut self, item: &ItemRef) -> bool {
        let Some(Ok(next)) = self.snapshot.as_ref().map(|s| Detail::open(item, s)) else {
            return false;
        };
        if self.detail.as_ref().is_some_and(|open| open.is_about(item)) {
            return true;
        }
        // Two stories that name each other must not make the way longer.
        let step = self.way.iter().position(|detail| detail.is_about(item));
        if let Some(step) = step {
            self.way.truncate(step + 1);
            self.go_back();
            return true;
        }
        if let Some(mut before) = self.detail.replace(next) {
            before.leave();
            self.way.push(before);
        }
        let too_many = self.way.len().saturating_sub(MOST_STEPS);
        self.way.drain(..too_many);
        true
    }

    /// Opens the story from before as it was, or else the screen. Stories that
    /// are gone are skipped.
    pub(super) fn go_back(&mut self) {
        self.detail = None;
        while let Some(mut detail) = self.way.pop() {
            let snapshot = self.snapshot.as_ref();
            if snapshot.is_some_and(|snapshot| detail.follow(snapshot).is_ok()) {
                self.detail = Some(detail);
                return;
            }
        }
    }

    /// Closes the open story, and with it the way to it.
    pub(super) fn leave_stories(&mut self) {
        self.detail = None;
        self.way.clear();
    }
}
