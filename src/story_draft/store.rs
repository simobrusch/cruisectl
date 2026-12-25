//! Keeps drafts on disk, one file each.
//!
//! A save writes a new file beside the old one and then gives it the old one's
//! name, so a crash leaves one of the two and never half of one. A lock lets one
//! window change files at a time, and a file that isn't what the window saw last
//! is never replaced.

use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use jiff::{Timestamp, ToSpan};
use thiserror::Error;
use uuid::Uuid;

use super::draft::{Draft, Saved};
use super::editing::EditorFiles;
use super::edits::EditStore;
use super::hints::TextProblem;
use super::keep::{copy_id, discard};
use super::plan::{OnDisk, plan};
use super::posts::PostStore;
use super::record::{LARGEST, Unread, encode, read, write_through};
use super::wait::{Lock, PATIENCE, Wait, show_turn};
use crate::clean::clean;
use crate::paths::{Paths, create_private_dir};

const LOCK_PAUSE: Duration = Duration::from_millis(20);
/// Of the time in the lock file, always the same so that it is replaced whole.
const TIME_LENGTH: usize = 20;
const LOCK: &str = ".lock";
/// Of a file that isn't complete yet.
pub(super) const PARTIAL: &str = ".partial";

/// The drafts of one profile. Several cruisectl windows can use it at once.
#[derive(Clone, Debug)]
pub struct DraftStore {
    pub(super) folder: PathBuf,
    pub(super) profile: String,
    editing: EditorFiles,
    edits: EditStore,
    posts: PostStore,
    disk: Disk,
    /// How long one change of others may take.
    patience: Duration,
    /// How many seconds the clock runs ahead.
    #[cfg(test)]
    pub(crate) ahead: std::sync::Arc<std::sync::atomic::AtomicI64>,
    /// How many seconds pass whenever someone looks at the clock.
    #[cfg(test)]
    pub(crate) pace: std::sync::Arc<std::sync::atomic::AtomicI64>,
    /// If a test sets this to 1, the next save waits until it's 0 again. With 2,
    /// it is the one after that.
    #[cfg(test)]
    pub(crate) held: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Removals wait as long as a test has this on.
    #[cfg(test)]
    pub(crate) keeps_all: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// What a save needs from the computer, so that tests can let it fail.
#[derive(Clone, Copy, Debug)]
struct Disk {
    write: fn(&mut File, &[u8]) -> io::Result<()>,
    rename: fn(&Path, &Path) -> io::Result<()>,
    /// Makes the names in a folder last.
    sync: fn(&Path) -> io::Result<()>,
    now: fn() -> Timestamp,
}

#[derive(Debug, Default)]
pub struct Drafts {
    /// The one saved last comes first.
    pub drafts: Vec<Draft>,
    /// Tell the user about them, since they may hold typed text.
    pub unreadable: Vec<UnreadableDraft>,
}

/// A file that is no draft we can read. It stays where it is until the user wants
/// [`DraftStore::discard_unreadable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableDraft {
    pub path: PathBuf,
    pub reason: String,
}

/// One line that is safe to show.
impl fmt::Display for UnreadableDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = clean(&self.path.display().to_string());
        write!(
            f,
            "Could not read the draft {path}: {}",
            clean(&self.reason)
        )
    }
}

#[derive(Debug, Error)]
pub enum DraftError {
    #[error("Could not use the folder for drafts, {}: {source}. Check its permissions.", path.display())]
    Folder { path: PathBuf, source: io::Error },
    #[error(
        "Could not change the draft in {}: {source}. Check the disk space and the folder's \
         permissions, then try again.",
        path.display()
    )]
    File { path: PathBuf, source: io::Error },
    #[error(
        "Could not read which drafts became stories, in {}: {reason}. Check its permissions. If \
         it is damaged, remove it.",
        path.display()
    )]
    Finished { path: PathBuf, reason: String },
    #[error(
        "Could not change the draft, because another change takes too long. The disk may be very \
         slow, or another cruisectl hangs: close that one. Then try again."
    )]
    Busy,
    /// `other` is what is on disk, `None` if the draft was removed or can't be
    /// read. `kept` is the draft that holds what was typed here since the last
    /// save, `None` if there was nothing new. Go on with both, for example with
    /// [`Draft::with_typed`].
    #[error("{} {}", about(other.as_deref()), match kept {
        Some(_) => "What was typed here was not sent; it is a draft of its own now.",
        None => "Nothing new was typed here, so nothing was saved, sent or removed.",
    })]
    Changed {
        other: Option<Box<Draft>>,
        kept: Option<Box<Draft>>,
    },
    /// Like [`DraftError::Changed`], but what was typed here is only in memory:
    /// keep it on screen, with this error.
    #[error(
        "{} What was typed here could not be saved, so keep this window open. {source}",
        about(other.as_deref())
    )]
    NotKept {
        other: Option<Box<Draft>>,
        source: Box<DraftError>,
    },
    /// Typed text may be left out of the story. See [`Draft::problems`].
    #[error("The draft was not sent. Line {}: {}", .0.line, .0.message)]
    Problem(TextProblem),
    #[error("The draft is larger than 4 MB, so it was not saved. Shorten its text.")]
    TooLarge,
    #[error("Could not save the draft: {0}. Please report this.")]
    Encode(#[from] serde_json::Error),
}

impl DraftStore {
    pub fn new(paths: &Paths) -> Self {
        Self {
            folder: paths.data_dir.join("drafts"),
            profile: paths.profile.name().into(),
            editing: EditorFiles::new(paths),
            edits: EditStore::new(paths),
            posts: PostStore::new(paths),
            disk: Disk {
                write: write_through,
                rename: |from, to| fs::rename(from, to),
                sync: |folder| File::open(folder)?.sync_all(),
                now: Timestamp::now,
            },
            patience: PATIENCE,
            #[cfg(test)]
            ahead: std::sync::Arc::default(),
            #[cfg(test)]
            pace: std::sync::Arc::default(),
            #[cfg(test)]
            held: std::sync::Arc::default(),
            #[cfg(test)]
            keeps_all: std::sync::Arc::default(),
        }
    }

    /// The texts on their way from the user's editor into a draft.
    pub fn editing(&self) -> &EditorFiles {
        &self.editing
    }

    /// The changes of stories that Jira has.
    pub fn edits(&self) -> EditStore {
        self.edits.clone()
    }

    /// The comments and the time that aren't in Jira yet.
    pub fn posts(&self) -> &PostStore {
        &self.posts
    }

    /// Removes everything, for the demo.
    pub fn clear(&self) -> io::Result<()> {
        self.editing.clear()?;
        self.edits.clear()?;
        self.posts.clear()?;
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The time that counts for the tries of a draft.
    pub fn now(&self) -> Timestamp {
        let now = (self.disk.now)();
        #[cfg(test)]
        let now = {
            use std::sync::atomic::Ordering::Relaxed;
            let ahead = self.ahead.fetch_add(self.pace.load(Relaxed), Relaxed);
            now + jiff::SignedDuration::from_secs(ahead)
        };
        now
    }

    /// Saves a draft. If the one on disk was changed or removed by another
    /// window, or can't be read, that stays and this becomes a draft of its own.
    ///
    /// But then a draft that is to be sent is stopped. Its text becomes a draft of
    /// its own that was never sent, if anything was typed since the last save.
    /// Without anything new, no draft is made. [`DraftError::Changed`] has both
    /// versions. With [`DraftError::NotKept`] the text is only in memory.
    ///
    /// A sent draft stays sent until it is saved as refused or missing: ask Jira
    /// first.
    ///
    /// Blocks while others change drafts, see [`Wait`]. After an error the old
    /// draft is still there. After a panic, save the same draft again.
    pub fn save(&self, draft: &Draft) -> Result<Saved, DraftError> {
        #[cfg(test)]
        self.wait_for_test();
        if draft.is_to_be_sent() {
            draft.text_to_send().map_err(DraftError::Problem)?;
        }
        let lock = self.lock()?;
        let rest = self.recover_before(draft, &lock);
        let on_disk = self.on_disk(draft.id);
        let Some(saved) = plan(draft, &on_disk, copy_id(rest.as_ref()), self.now()) else {
            return Err(self.stop(draft, on_disk, rest, &lock));
        };
        self.put(draft.after(&saved), saved.revision, &lock)?;
        discard(rest);
        Ok(saved)
    }

    #[cfg(test)]
    fn wait_for_test(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.held.load(SeqCst) > 1 {
            self.held.fetch_sub(1, SeqCst);
            return;
        }
        while self.held.load(SeqCst) == 1 {
            sleep(LOCK_PAUSE);
        }
    }

    /// All drafts of this profile, also those of saves that crashed. Blocks.
    pub fn all(&self) -> Result<Drafts, DraftError> {
        let folder_error = |source| self.folder_error(source);
        // A busy window does this itself with its next save.
        let lock = self.try_lock().ok().flatten();
        if let Some(lock) = &lock {
            self.recover(lock);
        }
        let now = self.now();
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Drafts::default()),
            entries => entries.map_err(folder_error)?,
        };
        let mut records = Vec::new();
        let mut unreadable = Vec::new();
        for entry in entries {
            let path = entry.map_err(folder_error)?.path();
            if !is_listed(&path) {
                continue;
            }
            match read(&path, &self.profile) {
                Ok(record) if lock.is_some() => records.push(self.with_past_tries(record, now)),
                Ok(record) => records.push(record),
                // Another window has just removed it.
                Err(Unread::Gone) => {}
                Err(Unread::Bad(reason)) => unreadable.push(UnreadableDraft { path, reason }),
            }
        }
        records.sort_by_key(|record| std::cmp::Reverse(record.saved_at));
        unreadable.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Drafts {
            drafts: records.into_iter().map(|record| record.draft).collect(),
            unreadable,
        })
    }

    pub(super) fn path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    pub(super) fn on_disk(&self, id: Uuid) -> OnDisk {
        match read(&self.path(id), &self.profile) {
            Ok(record) => OnDisk::Readable(Box::new(record.draft)),
            Err(Unread::Gone) => OnDisk::Nothing,
            Err(Unread::Bad(_)) => OnDisk::Unreadable,
        }
    }

    pub(super) fn lock(&self) -> Result<Lock, DraftError> {
        let is_new = !self.folder.exists();
        create_private_dir(&self.folder).map_err(|source| self.folder_error(source))?;
        if let Some(parent) = self.folder.parent().filter(|_| is_new) {
            self.sync(parent);
        }
        let mut wait = Wait::new(self.patience, Instant::now());
        loop {
            match self.try_lock() {
                Ok(Some(lock)) => {
                    show_turn(&lock);
                    return Ok(lock);
                }
                Ok(None) if wait.is_over(self.last_turn(), Instant::now()) => {
                    return Err(DraftError::Busy);
                }
                Ok(None) => sleep(LOCK_PAUSE),
                Err(source) => return Err(self.folder_error(source)),
            }
        }
    }

    /// When somebody got the lock last.
    fn last_turn(&self) -> Option<SystemTime> {
        let file = fs::metadata(self.folder.join(LOCK));
        file.and_then(|file| file.modified()).ok()
    }

    /// `None` if another window has it. The lock lasts as long as the file is
    /// open, also if we crash.
    fn try_lock(&self) -> io::Result<Option<Lock>> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        options.create(true).truncate(false).mode(0o600);
        let file = options.open(self.folder.join(LOCK))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Lock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Writes a draft into its own file. Needs the lock.
    pub(super) fn put(&self, draft: Draft, revision: Uuid, lock: &File) -> Result<(), DraftError> {
        let id = draft.id;
        let saved_at = next_time(lock, self.now());
        let bytes = encode(&self.profile, draft, revision, saved_at)?;
        if bytes.len() as u64 > LARGEST {
            return Err(DraftError::TooLarge);
        }
        self.write(id, &bytes)
            .map_err(|source| self.file_error(source))
    }

    pub(super) fn write(&self, id: Uuid, bytes: &[u8]) -> io::Result<()> {
        let target = self.path(id);
        // One that a crash left must not be in the way.
        let unique = Uuid::new_v4().simple();
        let partial = self.folder.join(format!(".{id}.{unique}{PARTIAL}"));
        self.write_as(&target, &partial, bytes)
    }

    /// Writes a file that may be lost in a crash, but never half written.
    /// `partial` is always the same one, so this needs the lock.
    pub(super) fn replace(&self, target: &Path, partial: &Path, bytes: &[u8]) -> io::Result<()> {
        match fs::remove_file(partial) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.write_as(target, partial, bytes)
    }

    fn write_as(&self, target: &Path, partial: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut file = options.open(partial)?;
        // The umask may have taken away the owner's rights too.
        let written = file
            .set_permissions(Permissions::from_mode(0o600))
            .and_then(|()| (self.disk.write)(&mut file, bytes))
            .and_then(|()| (self.disk.rename)(partial, target));
        if written.is_err() {
            // The error of the save is the one the user needs.
            let _ = fs::remove_file(partial);
            return written;
        }
        self.sync(target.parent().unwrap_or(&self.folder));
        Ok(())
    }

    /// Without this a power failure can bring back the old draft. The new one is
    /// in place, so a failure is no reason to report a failed save.
    fn sync(&self, folder: &Path) {
        if let Err(error) = (self.disk.sync)(folder) {
            tracing::warn!("could not make sure that drafts last: {}", error.kind());
        }
    }

    fn folder_error(&self, source: io::Error) -> DraftError {
        let path = self.folder.clone();
        DraftError::Folder { path, source }
    }

    pub(super) fn file_error(&self, source: io::Error) -> DraftError {
        let path = self.folder.clone();
        DraftError::File { path, source }
    }
}

fn about(other: Option<&Draft>) -> &'static str {
    match other {
        Some(_) => "Another window changed the draft, and its version stays as it is.",
        None => "The draft was removed in another window or can't be read.",
    }
}

/// Whether a file with this name should be a draft.
pub(super) fn is_listed(path: &Path) -> bool {
    path.extension() == Some("json".as_ref())
}

/// The time of a save, later than that of the one before even if the clock was
/// set back: the order of the drafts depends on it. The lock file holds it.
fn next_time(lock: &File, now: Timestamp) -> Timestamp {
    let mut text = [0; TIME_LENGTH];
    let read = lock.read_exact_at(&mut text, 0).ok();
    let last = read.and_then(|()| str::from_utf8(&text).ok()?.trim().parse().ok());
    let last = last.and_then(|last| Timestamp::from_microsecond(last).ok());
    let after_last = last.and_then(|last| last.checked_add(1.microsecond()).ok());
    let time = after_last.map_or(now, |after_last| now.max(after_last));
    let text = format!("{:>TIME_LENGTH$}", time.as_microsecond());
    if let Err(error) = lock.write_all_at(text.as_bytes(), 0) {
        // Only the order is at stake.
        tracing::warn!("could not keep the time of a draft: {}", error.kind());
    }
    time
}

#[cfg(test)]
#[path = "store_tests/mod.rs"]
mod tests;
