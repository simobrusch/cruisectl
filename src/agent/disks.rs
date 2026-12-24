//! Notices when a disk becomes full.

use std::future::pending;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use rustix::fs::statvfs;
use tokio::sync::watch;

/// How often to look at the free space.
const PAUSE: Duration = Duration::from_secs(3);
/// So much stays free on a disk, in bytes, or a tenth of a small one.
const FREE: u64 = 5_000_000_000;
/// The same for the number of files, which some disks limit.
const FREE_FILES: u64 = 100_000;

/// What a disk can hold.
#[derive(Clone, Copy, Debug)]
pub(super) struct Space {
    /// In bytes.
    pub free: u64,
    pub all: u64,
    /// How many more files there can be.
    pub free_files: u64,
    /// 0 if there is no limit.
    pub files: u64,
}

/// Tells about the disk that this folder is on.
pub(super) type Room = fn(&Path) -> Option<Space>;

/// `None` if the system doesn't say.
pub(super) fn room(folder: &Path) -> Option<Space> {
    let disk = statvfs(folder).ok()?;
    let bytes = |blocks: u64| blocks.saturating_mul(disk.f_frsize);
    Some(Space {
        free: bytes(disk.f_bavail),
        all: bytes(disk.f_blocks),
        free_files: disk.f_favail,
        files: disk.f_files,
    })
}

fn is_nearly_full(space: Space) -> bool {
    let has_few_files = space.files > 0 && space.free_files < FREE_FILES.min(space.files / 10);
    space.free < FREE.min(space.all / 10) || has_few_files
}

/// Looks at one disk until it is nearly full or `ends` is closed.
fn look_at(place: &Path, room: Room, says: &watch::Sender<bool>, ends: &Receiver<()>) {
    while !room(place).is_some_and(is_nearly_full) {
        if ends.recv_timeout(PAUSE) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
    says.send_replace(true);
}

/// Looks at disks as long as somebody has it.
///
/// A disk that is far away may not answer for a long time, so each has a thread of
/// its own, and nobody waits for that.
///
/// Between two looks, one command can still reserve all that is free. So a disk
/// can be full for a moment, and nothing of what was written is deleted.
#[derive(Clone)]
pub(super) struct Disks {
    is_full: watch::Receiver<bool>,
    /// The threads end when these are closed.
    _looks: Arc<Vec<Sender<()>>>,
}

impl Default for Disks {
    fn default() -> Self {
        Self::watch(Vec::new(), room)
    }
}

impl Disks {
    /// The disks that these places are on.
    pub fn watch(places: Vec<PathBuf>, room: Room) -> Self {
        let (says, is_full) = watch::channel(false);
        let begin = |place: PathBuf| {
            let (look, ends) = channel();
            let says = says.clone();
            let thread = thread::Builder::new().name("disk watcher".into());
            let begun = thread.spawn(move || look_at(&place, room, &says, &ends));
            if let Err(error) = &begun {
                tracing::warn!("could not watch a disk: {}", error.kind());
            }
            begun.ok().map(|_| look)
        };
        let looks = places.into_iter().filter_map(begin).collect();
        Self {
            is_full,
            _looks: Arc::new(looks),
        }
    }

    /// Waits until one of them is nearly full, if that ever happens.
    pub async fn full(&mut self) {
        // An error means that nobody looks at any.
        if self.is_full.wait_for(|is_full| *is_full).await.is_err() {
            pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;
    const FULL: Space = Space {
        free: GB,
        all: 900 * GB,
        free_files: 1_000_000,
        files: 60_000_000,
    };

    #[test]
    fn a_disk_needs_room_for_bytes_and_files() {
        let bytes = |free, all| Space { free, all, ..FULL };
        let files = |free_files, files| Space {
            free: 800 * GB,
            free_files,
            files,
            ..FULL
        };
        for (space, is_full) in [
            (bytes(6 * GB, 900 * GB), false),
            (bytes(4 * GB, 900 * GB), true),
            // A small disk may be fuller.
            (bytes(3 * GB, 20 * GB), false),
            (bytes(GB, 20 * GB), true),
            (files(200_000, 60_000_000), false),
            (files(90_000, 60_000_000), true),
            (files(90_000, 800_000), false),
            (files(70_000, 800_000), true),
            // Some have no limit for files.
            (files(0, 0), false),
        ] {
            assert_eq!(is_nearly_full(space), is_full, "{space:?}");
        }
        let here = room(Path::new("/")).expect("a disk");
        assert!(here.free <= here.all && here.all > 0);
        assert!(here.free_files <= here.files);
    }
}
