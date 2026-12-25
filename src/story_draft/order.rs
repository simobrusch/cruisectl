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

#[derive(Clone, Copy, Debug)]
pub(super) struct Place(u64);

impl Order {
    pub fn next(&self, id: Uuid, work: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.at(self.place(), id, work)
    }

    /// Whatever takes one later is newer. Something that changes several files needs
    /// one place for all of them before it waits for the first: else its last step
    /// would count as newer than what came meanwhile.
    pub fn place(&self) -> Place {
        Place(self.numbers.fetch_add(1, Ordering::Relaxed))
    }

    /// Does nothing if a newer one for this file is done already.
    pub fn at(
        &self,
        Place(number): Place,
        id: Uuid,
        work: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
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

    /// The same until this is dropped, for a test that awaits something meanwhile.
    #[cfg(test)]
    pub fn hang(&self) -> std::sync::mpsc::Sender<()> {
        let (release, released) = std::sync::mpsc::channel();
        let (begin, begun) = std::sync::mpsc::channel();
        let order = self.clone();
        std::thread::spawn(move || {
            let _held = order.hold();
            begin.send(()).expect("somebody waits");
            // It only ends because the sender is gone.
            let _ = released.recv();
        });
        begun.recv().expect("held");
        release
    }

    /// How many have come so far.
    #[cfg(test)]
    pub fn count(&self) -> u64 {
        self.numbers.load(Ordering::Relaxed)
    }
}
