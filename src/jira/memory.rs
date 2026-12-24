//! What a new login of the same account goes on with.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::outline::Outline;
use super::own::Own;
use super::worklog::Tracking;

/// Belongs to one account and its board.
#[derive(Default)]
pub struct Memory {
    /// The ID of the person that Jira named for the login.
    person: Mutex<Option<String>>,
    /// What the last fetch found out, for changes during the next one.
    outline: Mutex<Option<Outline>>,
    /// How the site tracks time.
    tracking: Mutex<Option<Tracking>>,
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

    pub(super) fn keep_tracking(&self, tracking: Tracking) {
        *lock(&self.tracking) = Some(tracking);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
