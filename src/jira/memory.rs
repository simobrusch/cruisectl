//! What a new login of the same account goes on with.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use super::outline::Outline;
use super::own::Own;
use super::worklog::Tracking;

/// So often at most, stories ask how time is tracked.
const ASKED_AGAIN: Duration = Duration::from_secs(10 * 60);

/// Belongs to one account and its board.
#[derive(Default)]
pub struct Memory {
    /// The ID of the person that Jira named for the login.
    person: Mutex<Option<String>>,
    /// What the last fetch found out, for changes during the next one.
    outline: Mutex<Option<Outline>>,
    /// How the site tracks time.
    tracking: Mutex<Option<Tracking>>,
    /// When a story last asked for that.
    asked: Mutex<Option<Instant>>,
    pub(super) own: Own,
}

impl Memory {
    /// Forgets everything unless it is about this person. Without one, nobody is
    /// logged in.
    pub fn keep_for(&self, person: Option<&str>) {
        let mut known = lock(&self.person);
        if known.as_deref() != person {
            *known = person.map(String::from);
            *lock(&self.outline) = None;
            *lock(&self.tracking) = None;
            *lock(&self.asked) = None;
            self.own.forget();
        }
    }

    pub(super) fn outline(&self) -> Option<Outline> {
        lock(&self.outline).clone()
    }

    pub(super) fn keep_outline(&self, outline: Outline) {
        *lock(&self.outline) = Some(outline);
    }

    pub(super) fn tracking(&self) -> Option<Tracking> {
        *lock(&self.tracking)
    }

    /// Whether it is time to ask again. A yes stays, and so does an answer to
    /// this: the next one is a `false`.
    pub(super) fn wants_tracking(&self) -> bool {
        if matches!(self.tracking(), Some(Tracking::On(_))) {
            return false;
        }
        let mut asked = lock(&self.asked);
        let is_time = asked.is_none_or(|at| at.elapsed() >= ASKED_AGAIN);
        if is_time {
            *asked = Some(Instant::now());
        }
        is_time
    }

    pub(super) fn keep_tracking(&self, tracking: Tracking) {
        *lock(&self.tracking) = Some(tracking);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
