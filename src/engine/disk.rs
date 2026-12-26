//! The store and what waits to be saved there.
//!
//! A database can be slow or locked. So nobody uses it on the thread of the engine, which
//! just adds to the queue.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::oneshot::Receiver;
use tokio::sync::watch;
use uuid::Uuid;

use super::save_queue::{Job, Part, SaveQueue};
use super::trouble::Source;
use crate::domain::{JiraAccount, LogEntry, ReviewDraft};
use crate::store::{
    self, Cached, Loaded, Meta, PrLink, RemarkAnswer, SavedDeed, SavedReady, SavedSession, Store,
    StoreError,
};

/// How long to try while another program has locked the database.
const LOCKED_LIMIT: Duration = Duration::from_secs(5);

/// Clones share the same store.
#[derive(Clone)]
pub struct Disk(Arc<Shared>);

struct Shared {
    /// Only for the start and for [`Disk::save_waiting`]: it can take long.
    store: Arc<Mutex<Store>>,
    /// Where the store is, for when it is in use.
    database: PathBuf,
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
            database: store.path().to_path_buf(),
            store: Arc::new(Mutex::new(store)),
            queue: Mutex::default(),
            is_saving: watch::Sender::new(false),
            #[cfg(test)]
            lag: Mutex::default(),
        }))
    }

    /// For those who save with their own patience and wait for each save. Never lock it on
    /// the thread of the engine.
    pub fn shared(&self) -> Arc<Mutex<Store>> {
        self.0.store.clone()
    }

    pub fn load<T: Cached>(&self) -> Result<Loaded<T>, StoreError> {
        lock(&self.0.store).load()
    }

    pub fn answers(&self) -> Result<Loaded<RemarkAnswer>, StoreError> {
        lock(&self.0.store).answers()
    }

    pub fn links(&self) -> Result<Loaded<PrLink>, StoreError> {
        lock(&self.0.store).links()
    }

    pub fn deeds(&self) -> Result<Loaded<SavedDeed>, StoreError> {
        lock(&self.0.store).deeds()
    }

    pub fn drafts(&self) -> Result<Loaded<ReviewDraft>, StoreError> {
        lock(&self.0.store).drafts()
    }

    pub fn load_sessions(&self) -> Result<Loaded<SavedSession>, StoreError> {
        lock(&self.0.store).load_sessions()
    }

    pub fn load_meta(&self) -> Result<Option<Meta>, StoreError> {
        lock(&self.0.store).load_meta()
    }

    pub fn load_account(&self) -> Result<Option<JiraAccount>, StoreError> {
        lock(&self.0.store).load_account()
    }

    pub fn ready_records(&self) -> Result<Loaded<SavedReady>, StoreError> {
        lock(&self.0.store).ready_records()
    }

    /// Whether the last run left a board that has to go.
    pub fn is_marked(&self) -> bool {
        store::is_marked(&self.0.database)
    }

    /// Leaves the board to the next start. Blocks, but not for the store.
    pub fn mark(&self) -> io::Result<()> {
        store::mark(&self.0.database)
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

    /// See [`SaveQueue::add_sent`].
    pub fn add_sent(&self, entry: LogEntry) -> Receiver<Result<(), String>> {
        self.queue().add_sent(entry)
    }

    /// See [`SaveQueue::give_up_sent`].
    pub fn give_up_sent(&self, id: Uuid) {
        self.queue().give_up_sent(id);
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

    /// If something waits and nobody saves it, the caller has to call
    /// [`Disk::save_waiting`] now, and then [`Saving::end`].
    pub fn begin(&self) -> Option<Saving> {
        let queue = self.queue();
        let begins = queue.has_work() && !*self.0.is_saving.borrow();
        begins.then(|| {
            self.0.is_saving.send_replace(true);
            Saving {
                disk: self.clone(),
                has_ended: false,
            }
        })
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
            reports.extend(self.run(job));
        }
        reports
    }

    fn next_job(&self) -> Option<Job> {
        self.queue().next()
    }

    fn run(&self, job: Job) -> Option<Report> {
        match job {
            Job::Entry(entry) => {
                let append = |store: &mut Store| store.append_log(&entry);
                let saved = self.patiently(append, SaveQueue::is_closed);
                Some(self.queue().log_done(saved))
            }
            Job::Part(part) => {
                let saved = self.patiently(&part.save, SaveQueue::is_urgent);
                self.queue().part_done(part, saved)
            }
        }
    }

    /// SQLite itself waits only for a moment, so that nothing urgent has to wait
    /// for a locked database.
    fn patiently(
        &self,
        save: impl Fn(&mut Store) -> Result<(), StoreError>,
        must_stop: impl Fn(&SaveQueue) -> bool,
    ) -> Result<(), StoreError> {
        let mut store = lock(&self.0.store);
        let start = Instant::now();
        loop {
            let saved = save(&mut store);
            let is_locked = matches!(&saved, Err(error) if error.is_locked());
            if !is_locked || start.elapsed() >= LOCKED_LIMIT || must_stop(&self.queue()) {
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

/// Only one at a time exists for a disk. If its task ends early, for example with
/// a panic, the next one can begin.
pub struct Saving {
    disk: Disk,
    has_ended: bool,
}

impl Saving {
    /// Whether everything is saved. If not, the caller has to go on.
    pub fn end(&mut self) -> bool {
        let queue = self.disk.queue();
        self.has_ended = !queue.has_work();
        if self.has_ended {
            self.disk.0.is_saving.send_replace(false);
        }
        self.has_ended
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        // Otherwise the next one may have begun already.
        if !self.has_ended {
            self.disk.0.is_saving.send_replace(false);
        }
    }
}

#[cfg(test)]
mod tests;
