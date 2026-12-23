//! Since when a question is on the screen.

use std::cell::Cell;

use jiff::{SignedDuration, Timestamp};

/// Until then, a key was meant for what the screen showed before.
const TOO_SOON: SignedDuration = SignedDuration::from_millis(400);
/// Nothing waits longer than this between the terminal and here. A time from
/// before that means that the clock was set back.
const LONGEST_WAIT: SignedDuration = SignedDuration::from_secs(10);

#[derive(Debug, Default)]
pub(super) struct Shown(Cell<Option<Timestamp>>);

impl Shown {
    pub fn note(&self, now: Timestamp) {
        self.0.set(self.0.get().or(Some(now)));
    }

    pub fn was_drawn(&self) -> bool {
        self.0.get().is_some()
    }

    /// Whether a key can be an answer to it.
    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.0.get().is_some_and(|since| {
            !was_before(now, since)
                && !(SignedDuration::ZERO..TOO_SOON).contains(&now.duration_since(since))
        })
    }
}

/// Whether something happened before the frame, but is handled only now.
pub(super) fn was_before(now: Timestamp, frame: Timestamp) -> bool {
    let early = frame.duration_since(now);
    early.is_positive() && early <= LONGEST_WAIT
}
