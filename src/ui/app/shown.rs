//! Since when a question is on the screen.

use std::cell::Cell;

use jiff::{SignedDuration, Timestamp};

/// Until then, a key was meant for what the screen showed before.
const TOO_SOON: SignedDuration = SignedDuration::from_millis(400);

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
            let elapsed = now.duration_since(since);
            // The clock may have been set back.
            elapsed.is_negative() || elapsed >= TOO_SOON
        })
    }
}
