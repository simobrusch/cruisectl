//! What the times of its tries say about a deed. They are all by our own clock, which
//! somebody can set back.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use super::after::last_look;
use crate::store::SavedDeed;

/// Only the result of so new a try answers another wish for the same.
const SAME_TRY: SignedDuration = SignedDuration::from_mins(2);

impl SavedDeed {
    /// Whether what is found can be from an older try than the last one.
    pub fn has_older_try(&self) -> bool {
        self.deed.is_sought_by_time() && self.first_sent_at != self.sent_at
    }

    /// Whether a new wish for the same can still mean what is found.
    pub fn is_same_try(&self, now: Timestamp) -> bool {
        let at = if self.has_older_try() {
            self.first_sent_at
        } else {
            self.sent_at
        };
        now.duration_since(at).abs() < SAME_TRY
    }

    /// Whether nobody can tell which try did what is found, and it matters.
    pub fn is_one_of_many(&self, now: Timestamp) -> bool {
        self.has_older_try() && !self.is_same_try(now)
    }

    /// Whether it was sent so long ago that GitHub would show it by now. If our
    /// clock was set back since, nobody knows how long that is.
    pub fn is_shown_by(&self, now: Timestamp) -> bool {
        let passed = Duration::try_from(now.duration_since(self.sent_at));
        passed.is_ok_and(|passed| passed >= last_look(&self.deed))
    }
}
