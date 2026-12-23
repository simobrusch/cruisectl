//! The store and what waits to be saved there.
//!
//! A database can be slow or locked. So only one thread uses it, which is not
//! the one of the engine, and the engine just adds to the queue.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::oneshot::Receiver;
use tokio::sync::watch;

use super::save_queue::{Job, Part, SaveQueue};
use super::trouble::Source;
use crate::domain::LogEntry;
use crate::store::{Cached, Loaded, Meta, Store, StoreError};

/// How long to try while another program has locked the database.
const LOCKED_LIMIT: Duration = Duration::from_secs(5);

/// Clones share the same store.
#[derive(Clone)]
pub struct Disk(Arc<Shared>);

struct Shared {
    /// Only for the start and for [`Disk::save_waiting`]: it can take long.
    store: Mutex<Store>,
    /// Never locked for longer than a look.
    queue: Mutex<SaveQueue>,
    is_saving: watch::Sender<bool>,
    /// How long a slow disk takes by the clock of the tests.
    #[cfg(test)]
    lag: Mutex<Duration>,
}

/// How a save ended.
pub struct Report {
    pub source: Source,
    pub name: &'static str,
    pub saved: Result<(), StoreError>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic leaves the database as it was before or after a write.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Disk {
    pub fn new(store: Store) -> Self {
        Self(Arc::new(Shared {
            store: Mutex::new(store),
            queue: Mutex::default(),
            is_saving: watch::Sender::new(false),
            #[cfg(test)]
            lag: Mutex::default(),
        }))
    }

    pub fn load<T: Cached>(&self) -> Result<Loaded<T>, StoreError> {
        lock(&self.0.store).load()
    }

    pub fn load_meta(&self) -> Result<Option<Meta>, StoreError> {
        lock(&self.0.store).load_meta()
    }

    pub fn recent_log(&self, limit: usize) -> Result<Loaded<LogEntry>, StoreError> {
        lock(&self.0.store).recent_log(limit)
    }

    pub fn open_log(&self) -> Result<Vec<LogEntry>, StoreError> {
        lock(&self.0.store).open_log()
    }

    fn queue(&self) -> MutexGuard<'_, SaveQueue> {
        lock(&self.0.queue)
    }

    pub fn add_entry(&self, entry: LogEntry) {
        self.queue().add_entry(entry);
    }

    /// Leaves it to the next save of the log.
    pub fn add_quietly(&self, entry: LogEntry) {
        self.queue().add_quietly(entry);
    }

    /// See [`SaveQueue::add_sent`].
    pub fn add_sent(&self, entry: LogEntry) -> Receiver<Result<(), String>> {
        self.queue().add_sent(entry)
    }

    /// Tries again to save what the log lacks.
    pub fn retry_log(&self) {
        self.queue().retry_log();
    }

    /// Saves data that replaces the last one of this source, also if that still
    /// waits. So `save` has to save all of it.
    pub fn save(
        &self,
        source: Source,
        name: &'static str,
        save: impl Fn(&mut Store) -> Result<(), StoreError> + Send + 'static,
    ) {
        let save = Box::new(save);
        self.queue().add_part(Part { source, name, save });
    }

    /// See [`SaveQueue::lacks`].
    pub fn lacks(&self, source: Source) -> bool {
        self.queue().lacks(source)
    }

    /// Whether the caller has to call [`Disk::save_waiting`] now, and then
    /// [`Disk::end`]. Only one at a time gets a yes.
    pub fn begin(&self) -> bool {
        let queue = self.queue();
        let begins = queue.has_work() && !*self.0.is_saving.borrow();
        if begins {
            self.0.is_saving.send_replace(true);
        }
        begins
    }

    /// Whether everything is saved. If not, the caller has to go on.
    pub fn end(&self) -> bool {
        let queue = self.queue();
        let ends = !queue.has_work();
        if ends {
            self.0.is_saving.send_replace(false);
        }
        ends
    }

    /// Returns once nobody saves anything.
    pub async fn until_idle(&self) {
        let mut is_saving = self.0.is_saving.subscribe();
        // An error would mean that the sender is gone, but `self` holds it.
        let _ = is_saving.wait_for(|is_saving| !is_saving).await;
    }

    /// Saves one after the other. This blocks the thread.
    pub fn save_waiting(&self) -> Vec<Report> {
        let mut reports = Vec::new();
        while let Some(job) = self.next_job() {
            reports.push(self.run(job));
        }
        reports
    }

    fn next_job(&self) -> Option<Job> {
        self.queue().next()
    }

    fn run(&self, job: Job) -> Report {
        match job {
            Job::Entry(entry) => {
                let saved = self.patiently(|store| store.append_log(&entry));
                self.queue().log_done(saved)
            }
            Job::Part(Part { source, name, save }) => {
                let saved = self.patiently(save);
                if saved.is_ok() {
                    self.queue().part_saved(source);
                }
                Report {
                    source,
                    name,
                    saved,
                }
            }
        }
    }

    /// SQLite itself waits only for a moment, so that a stop does not have to
    /// wait for a locked database.
    fn patiently(
        &self,
        save: impl Fn(&mut Store) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let mut store = lock(&self.0.store);
        let start = Instant::now();
        loop {
            let saved = save(&mut store);
            let is_locked = matches!(&saved, Err(error) if error.is_locked());
            if !is_locked || start.elapsed() >= LOCKED_LIMIT || self.queue().is_closed() {
                return saved;
            }
        }
    }

    /// A save panicked. Nobody knows what it did, so no action may rely on it.
    pub fn give_up_log(&self, why: &str) {
        self.queue().log_failed(why);
    }

    /// Saves nothing any more. Returns the names of what is not saved.
    pub fn close(&self) -> Vec<&'static str> {
        self.queue().close()
    }

    #[cfg(test)]
    pub fn be_slow(&self, lag: Duration) {
        *lock(&self.0.lag) = lag;
    }

    #[cfg(test)]
    pub async fn wait_for_slow_disk(&self) {
        let lag = *lock(&self.0.lag);
        if !lag.is_zero() {
            tokio::time::sleep(lag).await;
        }
    }

    #[cfg(test)]
    pub fn is_in_use(&self) -> bool {
        self.0.store.try_lock().is_err()
    }
}

#[cfg(test)]
mod tests;
