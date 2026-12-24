//! Whether an agent still does something, and how long it may go on.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use rustix::fs::{AtFlags, CWD, FileType, statat, statvfs};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, sleep_until};

/// How many files a look for changes may take in.
const MOST_FILES: usize = 1_000_000;
/// A program can wait longer for the end of a limit, but it could also only say
/// so. After this, its silence counts.
const MOST_WAIT: Duration = Duration::from_secs(3600);
/// How often to look at the free space.
const PAUSE: Duration = Duration::from_secs(3);
/// So much stays free on a disk, in bytes, or a tenth of a small one.
const FREE: u64 = 5_000_000_000;

/// How many bytes are free where this folder is, and how many there are.
pub(super) type Room = fn(&Path) -> Option<(u64, u64)>;

/// `None` if the system doesn't say.
pub(super) fn room(folder: &Path) -> Option<(u64, u64)> {
    let disk = statvfs(folder).ok()?;
    let bytes = |blocks: u64| blocks.saturating_mul(disk.f_frsize);
    Some((bytes(disk.f_bavail), bytes(disk.f_blocks)))
}

fn is_nearly_full((free, all): (u64, u64)) -> bool {
    free < FREE.min(all / 10)
}

/// Which limit was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    Time,
    Quiet,
    /// The disk is nearly full.
    Room,
}

pub(super) struct Watch {
    end: Instant,
    /// How long nothing may move.
    quiet: Option<Duration>,
    folders: Vec<PathBuf>,
    /// The last time that something moved. Files have the time of a clock, which
    /// also goes on while the computer sleeps.
    last: (Instant, SystemTime),
    /// The program waits until then.
    waits: Option<Instant>,
    /// Goes on even if nobody waits for it, or a program that writes all the
    /// time could keep us from ever looking.
    look: Option<JoinHandle<Option<SystemTime>>>,
    /// Places on disks that may not become full, and when to look at them next.
    disks: (Vec<PathBuf>, Room),
    next_disks: Instant,
}

impl Watch {
    /// Without `quiet`, only the time counts. Changes in the folders are signs
    /// of life.
    pub fn new(time: Duration, quiet: Option<Duration>, folders: Vec<PathBuf>) -> Self {
        let now = Instant::now();
        // Nothing takes a hundred years, and more could be too much to add.
        let time = time.min(Duration::from_secs(100 * 365 * 24 * 3600));
        Self {
            end: now + time,
            quiet,
            folders,
            last: (now, SystemTime::now()),
            waits: None,
            look: None,
            disks: (Vec::new(), room),
            next_disks: now,
        }
    }

    /// Also ends what fills the disks that these places are on.
    pub fn guard(&mut self, places: Vec<PathBuf>, room: Room) {
        self.disks = (places, room);
    }

    /// The program wrote a line.
    pub fn heard(&mut self) {
        self.last = (Instant::now(), SystemTime::now());
        self.waits = None;
    }

    /// The program tries again then, and it is silent until that. Not for longer
    /// than an hour, though.
    pub fn waits_until(&mut self, moment: Timestamp) {
        let wait = moment.duration_since(Timestamp::now());
        let wait = Duration::try_from(wait).unwrap_or_default().min(MOST_WAIT);
        self.waits = Instant::now().checked_add(wait);
    }

    /// Waits until a limit is reached. It may be given up and called again.
    pub async fn over(&mut self) -> Limit {
        loop {
            // Nothing waits here, or a program that writes all the time could keep
            // us from ever looking. It only asks the system for a few numbers.
            if self.next_disks <= Instant::now() {
                let (places, room) = &self.disks;
                if places
                    .iter()
                    .filter_map(|one| room(one))
                    .any(is_nearly_full)
                {
                    return Limit::Room;
                }
                self.next_disks = Instant::now() + PAUSE;
            }
            let next = self.next_disks;
            tokio::select! {
                biased;
                () = sleep_until(next) => {}
                limit = self.time_or_quiet() => return limit,
            }
        }
    }

    async fn time_or_quiet(&mut self) -> Limit {
        loop {
            let quiet_end = self.quiet_end();
            if self.look.is_none() {
                tokio::select! {
                    biased;
                    () = sleep_until(self.end) => return Limit::Time,
                    () = sleep_until(quiet_end.unwrap_or(self.end)) => {}
                }
            }
            let folders = &self.folders;
            let look = self.look.get_or_insert_with(|| {
                let folders = folders.clone();
                spawn_blocking(move || last_change(folders, MOST_FILES))
            });
            let changed = tokio::select! {
                biased;
                () = sleep_until(self.end) => return Limit::Time,
                changed = look => changed,
            };
            self.look = None;
            // If the look failed, nobody knows, so there is still the time.
            if let Some(changed) = changed.unwrap_or_else(|_| Some(SystemTime::now())) {
                self.moved(changed);
            }
            // A line may have come during the look.
            if self.quiet_end().is_some_and(|end| end <= Instant::now()) {
                return Limit::Quiet;
            }
        }
    }

    fn quiet_end(&self) -> Option<Instant> {
        let last = self
            .waits
            .map_or(self.last.0, |waits| waits.max(self.last.0));
        self.quiet.and_then(|quiet| last.checked_add(quiet))
    }

    fn moved(&mut self, changed: SystemTime) {
        if changed <= self.last.1 {
            return;
        }
        let now = (Instant::now(), SystemTime::now());
        let ago = now.1.duration_since(changed).unwrap_or_default();
        // Older than our last sign of life by one clock only: it has slept.
        let moment = now
            .0
            .checked_sub(ago)
            .filter(|moment| *moment > self.last.0);
        self.last = (moment.unwrap_or(now.0), changed.min(now.1));
    }
}

/// When something below was last changed in any way. Nobody can set this time.
/// Links are not followed, and what can't be read is left out.
/// More than `most` files count as a change, since nobody can look at them all.
fn last_change(folders: Vec<PathBuf>, most: usize) -> Option<SystemTime> {
    let mut last = None;
    let mut open = folders;
    let mut count = 0;
    while let Some(path) = open.pop() {
        count += 1;
        if count > most {
            return Some(SystemTime::now());
        }
        let Ok(data) = statat(CWD, &path, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        let seconds = u64::try_from(data.st_ctime).unwrap_or_default();
        let part = u32::try_from(data.st_ctime_nsec).unwrap_or_default();
        let changed = SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, part));
        last = last.max(changed);
        if FileType::from_raw_mode(data.st_mode).is_dir() {
            let entries = path.read_dir().into_iter().flatten();
            open.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;
    use tokio::time::{sleep, timeout};

    use super::*;

    const LONG: Duration = Duration::from_secs(1000);
    const SHORT: Duration = Duration::from_millis(300);

    /// Whether it goes on for longer than `SHORT`, and then ends.
    async fn is_later(watch: &mut Watch) -> bool {
        let begun = Instant::now();
        let limit = timeout(Duration::from_secs(20), watch.over()).await;
        assert_eq!(limit, Ok(Limit::Quiet));
        begun.elapsed() >= SHORT * 2
    }

    #[tokio::test]
    async fn the_time_ends_also_what_moves() {
        let mut watch = Watch::new(SHORT, Some(LONG), Vec::new());
        watch.heard();
        assert_eq!(watch.over().await, Limit::Time);
        let mut watch = Watch::new(SHORT, None, Vec::new());
        assert_eq!(watch.over().await, Limit::Time);
    }

    #[tokio::test]
    async fn a_known_wait_is_not_quiet() {
        let mut watch = Watch::new(LONG, Some(SHORT), Vec::new());
        assert!(!is_later(&mut watch).await);
        let mut watch = Watch::new(LONG, Some(SHORT), Vec::new());
        watch.waits_until(Timestamp::now() + SHORT * 2);
        assert!(is_later(&mut watch).await);
        // One in the past changes nothing.
        let mut watch = Watch::new(LONG, Some(SHORT), Vec::new());
        watch.waits_until(Timestamp::UNIX_EPOCH);
        assert!(!is_later(&mut watch).await);
    }

    /// The agent itself could have said that it waits until next year.
    #[tokio::test(start_paused = true)]
    async fn a_wait_is_quiet_after_an_hour() {
        let mut watch = Watch::new(LONG * 100, Some(SHORT), Vec::new());
        let begun = Instant::now();
        watch.waits_until(Timestamp::now() + LONG * 50);
        assert_eq!(watch.over().await, Limit::Quiet);
        let took = begun.elapsed();
        assert!(took >= MOST_WAIT && took < MOST_WAIT + LONG, "{took:?}");
    }

    #[test]
    fn more_files_than_anybody_can_look_at_are_a_change() {
        let folder = TempDir::new().expect("temp dir");
        fs::write(folder.path().join("one"), "").expect("write");
        let before = SystemTime::now() + LONG;
        let look = |most| last_change(vec![folder.path().into()], most);
        std::thread::sleep(Duration::from_millis(50));
        let now = SystemTime::now();
        assert!(look(2).is_some_and(|last| last < now));
        assert!(look(1).is_some_and(|last| last >= now && last < before));
    }

    #[tokio::test]
    async fn too_little_room_ends_what_moves() {
        const GB: u64 = 1_000_000_000;
        for (room, is_over) in [
            (Some((6 * GB, 900 * GB)), false),
            (Some((4 * GB, 900 * GB)), true),
            // A small disk may be fuller.
            (Some((3 * GB, 20 * GB)), false),
            (Some((GB, 20 * GB)), true),
            (None, false),
        ] {
            assert_eq!(room.is_some_and(is_nearly_full), is_over, "{room:?}");
        }
        let mut watch = Watch::new(SHORT, None, Vec::new());
        watch.guard(vec!["/".into()], |_| Some((1, 100)));
        assert_eq!(watch.over().await, Limit::Room);
        let mut watch = Watch::new(SHORT, None, Vec::new());
        watch.guard(vec!["/".into()], |_| None);
        assert_eq!(watch.over().await, Limit::Time);
        assert!(room(Path::new("/")).is_some_and(|(free, all)| free <= all && all > 0));
    }

    #[tokio::test]
    async fn a_look_that_is_given_up_goes_on() {
        let mut watch = Watch::new(LONG, Some(Duration::from_millis(20)), Vec::new());
        let looking = async {
            while timeout(Duration::from_millis(1), watch.over())
                .await
                .is_err()
            {}
        };
        timeout(Duration::from_secs(20), looking)
            .await
            .expect("it ends");
    }

    #[tokio::test]
    async fn only_what_is_inside_counts() {
        let folder = TempDir::new().expect("temp dir");
        let other = TempDir::new().expect("temp dir");
        symlink(other.path(), folder.path().join("link")).expect("link");
        fs::create_dir(folder.path().join("deep")).expect("create");
        sleep(Duration::from_millis(50)).await;
        for (place, is_inside) in [
            (other.path().into(), false),
            (folder.path().join("deep"), true),
        ] {
            let mut watch = Watch::new(LONG, Some(SHORT), vec![folder.path().into()]);
            let writing = async {
                sleep(Duration::from_millis(250)).await;
                fs::write(place.join("file"), "x").expect("write");
            };
            let begun = Instant::now();
            let (limit, ()) = tokio::join!(watch.over(), writing);
            assert_eq!(limit, Limit::Quiet);
            assert_eq!(begun.elapsed() > Duration::from_millis(500), is_inside);
        }
    }

    /// The clock went on, but not the time that we measure.
    #[test]
    fn a_change_before_the_computer_slept_counts() {
        let mut watch = Watch::new(LONG, Some(SHORT), Vec::new());
        watch.last.1 = SystemTime::now() - LONG;
        let before = watch.last.0;
        watch.moved(SystemTime::now() - LONG / 2);
        assert!(watch.last.0 > before);
        // An older one doesn't.
        let last = watch.last;
        watch.moved(SystemTime::now() - LONG);
        assert_eq!(watch.last, last);
    }
}
