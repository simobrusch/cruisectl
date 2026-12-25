//! Calls that block their thread, such as those to the keyring or to Git.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// Why there is no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("There was no answer in time. Try again.")]
pub struct NoAnswer;

/// Runs the call in a thread of its own and waits for it no longer than this.
/// Nothing can end the thread from outside, so it may go on without us. Within
/// Tokio, use this inside of `spawn_blocking`.
pub fn within<T: Send + 'static>(
    limit: Duration,
    call: impl FnOnce() -> T + Send + 'static,
) -> Result<T, NoAnswer> {
    begin(call)?.recv_timeout(limit).map_err(|_| NoAnswer)
}

fn begin<T: Send + 'static>(
    call: impl FnOnce() -> T + Send + 'static,
) -> Result<Receiver<T>, NoAnswer> {
    let (sender, result) = channel();
    let thread = thread::Builder::new().spawn(move || {
        // Nobody listens any more once the time is up.
        let _ = sender.send(call());
    });
    thread.map_err(|_| NoAnswer)?;
    Ok(result)
}

/// A call that comes again and again and can hang, such as a look at the settings, which
/// goes to folders on other disks.
pub struct Repeated<T>(Mutex<Option<Receiver<T>>>);

impl<T> Default for Repeated<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Send + 'static> Repeated<T> {
    /// Like [`within`], but as long as an earlier call hangs, no other one begins, and
    /// there is no answer at once. Else each one would cost another thread.
    pub fn within(
        &self,
        limit: Duration,
        call: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        let mut hanging = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(earlier) = &*hanging {
            // Its answer would be older than the question.
            if matches!(earlier.try_recv(), Err(TryRecvError::Empty)) {
                return Err(NoAnswer);
            }
            *hanging = None;
        }
        let result = begin(call)?;
        match result.recv_timeout(limit) {
            Ok(answer) => Ok(answer),
            Err(RecvTimeoutError::Disconnected) => Err(NoAnswer),
            Err(RecvTimeoutError::Timeout) => {
                *hanging = Some(result);
                Err(NoAnswer)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs::{self, File};
    use std::panic::resume_unwind;
    use std::path::Path;
    use std::time::Instant;

    use rustix::fs::{CWD, Mode, mkfifoat};

    use super::*;

    /// Whoever reads this file from now on hangs, as with a disk that is gone. So that a
    /// test fails instead of hanging too, each read ends after a while.
    pub(in crate::engine) fn hang(file: &Path) {
        let _ = fs::remove_file(file);
        mkfifoat(CWD, file, Mode::RUSR | Mode::WUSR).expect("should make a pipe");
        let file = file.to_path_buf();
        thread::spawn(move || {
            loop {
                thread::sleep(HANGS);
                // Whoever waits for a writer finds one, and then the end.
                if File::options().read(true).write(true).open(&file).is_err() {
                    return;
                }
            }
        });
    }

    pub(in crate::engine) const HANGS: Duration = Duration::from_secs(12);

    #[test]
    fn a_quick_call_returns_its_result() {
        assert_eq!(within(Duration::from_secs(30), || 7), Ok(7));
    }

    #[test]
    fn a_call_that_hangs_is_given_up() {
        let (_owner, unlocked) = channel::<()>();
        let start = Instant::now();

        let result = within(Duration::from_millis(50), move || {
            unlocked.recv_timeout(Duration::from_secs(5)).is_ok()
        });

        assert_eq!(result, Err(NoAnswer));
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn no_other_call_begins_while_one_hangs() {
        let calls = Repeated::default();
        let (owner, unlocked) = channel::<()>();
        let hangs = move || {
            let _ = unlocked.recv();
            1
        };
        let soon = Duration::from_millis(50);
        assert_eq!(calls.within(soon, hangs), Err(NoAnswer));

        let start = Instant::now();
        let long = Duration::from_secs(30);
        assert_eq!(calls.within(long, || 2), Err(NoAnswer));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "it says so at once"
        );

        // Its answer is an old one by now.
        drop(owner);
        let mut last = Err(NoAnswer);
        while last.is_err() && start.elapsed() < long {
            thread::sleep(Duration::from_millis(5));
            last = calls.within(long, || 3);
        }
        assert_eq!(last, Ok(3));
    }

    #[test]
    fn a_call_that_panics_does_not_stop_the_next_one() {
        let calls = Repeated::default();
        let long = Duration::from_secs(30);
        let result = calls.within(long, || resume_unwind(Box::new(1)));
        assert_eq!(result, Err(NoAnswer));
        assert_eq!(calls.within(long, || 2), Ok(2));
    }

    #[test]
    fn a_call_that_panics_is_no_answer() {
        let result = within::<()>(Duration::from_secs(30), || resume_unwind(Box::new(1)));
        assert_eq!(result, Err(NoAnswer));
    }
}
