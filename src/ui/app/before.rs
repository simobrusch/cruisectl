//! The frame before the last one. A click can be read just before a frame and
//! be handled after it, so it was meant for the frame before.

use jiff::Timestamp;
use ratatui::layout::Position;

use super::App;
use super::subject::Seen;
use crate::ui::Cmd;
use crate::ui::hits::{Hits, Target};

/// What the user saw until the last frame came.
#[derive(Debug)]
pub(super) struct Before {
    drawn_at: Timestamp,
    hits: Hits,
    seen: Seen,
}

impl App {
    /// Call this before the areas of a new frame are added.
    pub(super) fn keep_last_frame(&self) {
        let hits = self.hits.take();
        let seen = self.seen.take();
        self.before.replace(seen.map(|seen| Before {
            drawn_at: self.drawn_at.get(),
            hits,
            seen,
        }));
    }

    /// Whether a click from before the last frame can count. `is_second` is
    /// whether it is the second one of a double click: the first one can have
    /// moved what it selected by a few rows.
    pub(super) fn takes_early(&self, place: Position, now: Timestamp, is_second: bool) -> bool {
        let before = self.before.borrow();
        let before = before
            .as_ref()
            .filter(|before| before.drawn_at <= now && before.seen.snapshots == self.snapshots);
        // A dialog that just came can look like the one before it.
        let dialog = self.dialogs.front();
        dialog.is_none_or(|dialog| dialog.takes_answers(now))
            && before.is_some_and(|before| is_second || self.shows_the_same(before, place))
    }

    /// Whether the same thing is there in both frames, and stands for the same.
    fn shows_the_same(&self, before: &Before, place: Position) -> bool {
        let target = |hits: &Hits| hits.at(place).map(|hit| hit.target);
        let Some(target) =
            target(&self.hits).filter(|now| target(&before.hits).as_ref() == Some(now))
        else {
            return false;
        };
        let now = self.subject();
        match target {
            Target::Cmd(Cmd::Show(_)) => true,
            Target::Cmd(_) | Target::Change(..) | Target::Menu => {
                before.seen.subject.is_same_for(&target, &now)
            }
            _ => before.seen.subject.is_same_place(&now),
        }
    }
}
