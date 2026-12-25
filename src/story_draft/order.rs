//! The order of saves and removals in one folder.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use uuid::Uuid;

/// Lets one after the other write. A disk that hangs leaves some that nobody waits
/// for any more, and the lock isn't fair: one of those could come last and write
/// older words over newer ones, or bring back what was removed.
#[derive(Clone, Debug, Default)]
pub(super) struct Order {
    numbers: Arc<AtomicU64>,
    /// The newest number that is done, for each file.
    done: Arc<Mutex<HashMap<Uuid, u64>>>,
}

impl Order {
    /// Does nothing if a newer one for this file is done already.
    pub fn next(&self, id: Uuid, work: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        // Before it waits, so that it has its place from now on.
        let number = self.numbers.fetch_add(1, Ordering::Relaxed);
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        if done.get(&id).is_some_and(|newest| *newest > number) {
            return Ok(());
        }
        work()?;
        done.insert(id, number);
        Ok(())
    }

    #[cfg(test)]
    pub fn hold(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, u64>> {
        self.done.lock().expect("a lock")
    }

    /// How many have come so far.
    #[cfg(test)]
    pub fn count(&self) -> u64 {
        self.numbers.load(Ordering::Relaxed)
    }
}
