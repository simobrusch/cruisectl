//! Whether an agent still does something, and how long it may go on.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use rustix::fs::{AtFlags, CWD, FileType, statat};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, sleep_until};

/// More files than this count as a change, since nobody can look at them all.
const MOST_FILES: usize = 1_000_000;

/// Which limit was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    Time,
    Quiet,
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
        }
    }

    /// The program wrote a line.
    pub fn heard(&mut self) {
        self.last = (Instant::now(), SystemTime::now());
        self.waits = None;
    }

    /// The program tries again then, and it is silent until that.
    pub fn waits_until(&mut self, moment: Timestamp) {
        let wait = moment.duration_since(Timestamp::now());
        let wait = Duration::try_from(wait).unwrap_or_default();
        self.waits = Instant::now().checked_add(wait);
    }

    /// Waits until a limit is reached. It may be given up and called again.
    pub async fn over(&mut self) -> Limit {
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
                spawn_blocking(move || last_change(folders))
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
fn last_change(folders: Vec<PathBuf>) -> Option<SystemTime> {
    let mut last = None;
    let mut open = folders;
    let mut count = 0;
    while let Some(path) = open.pop() {
        count += 1;
        if count > MOST_FILES {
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
