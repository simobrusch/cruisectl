//! Calls that block their thread, such as those to the keyring or to Git.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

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

/// What took longer than this may be of quite another time.
const TOO_LATE: Duration = Duration::from_secs(60);

/// A call that comes again and again and can hang, such as a look at the settings, which
/// goes to folders on other disks. As long as one hangs, no other one begins, and there
/// is no answer at once. Else each one would cost another thread.
pub struct Repeated<T>(Mutex<Option<Late<T>>>);

/// A call that took longer than somebody wanted to wait.
struct Late<T> {
    /// With the time that it took.
    answer: Receiver<(Duration, T)>,
    /// Whether something may have changed since it began.
    is_outdated: bool,
}

impl<T> Default for Repeated<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Send + 'static> Repeated<T> {
    /// Like [`within`], so the answer is never older than the question.
    pub fn within(
        &self,
        limit: Duration,
        call: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        self.ask(limit, call, false)
    }

    /// The same, but if there is no answer in time, it is the one to an earlier question.
    /// So a call that is always slow has an answer too, the next time.
    pub fn lately(
        &self,
        limit: Duration,
        call: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        self.ask(limit, call, true)
    }

    fn ask(
        &self,
        limit: Duration,
        call: impl FnOnce() -> T + Send + 'static,
        takes_earlier: bool,
    ) -> Result<T, NoAnswer> {
        let mut late = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut earlier = None;
        if let Some(call) = &mut *late {
            call.is_outdated |= !takes_earlier;
            match call.answer.try_recv() {
                Err(TryRecvError::Empty) => return Err(NoAnswer),
                Ok((took, answer)) if !call.is_outdated && took < TOO_LATE => {
                    earlier = Some(answer);
                }
                Ok(_) | Err(TryRecvError::Disconnected) => {}
            }
            *late = None;
        }
        let began = Instant::now();
        let answer = begin(move || {
            let answer = call();
            (began.elapsed(), answer)
        })?;
        match answer.recv_timeout(limit) {
            Ok((_, answer)) => Ok(answer),
            Err(RecvTimeoutError::Disconnected) => Err(NoAnswer),
            Err(RecvTimeoutError::Timeout) => {
                *late = Some(Late {
                    answer,
                    is_outdated: false,
                });
                earlier.ok_or(NoAnswer)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::panic::resume_unwind;
    use std::path::Path;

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

    /// From now on, it takes this long to read the file, and then it has this text.
    pub(in crate::engine) fn slow_down(file: &Path, by: Duration, text: &str) {
        let _ = fs::remove_file(file);
        mkfifoat(CWD, file, Mode::RUSR | Mode::WUSR).expect("should make a pipe");
        let (file, text) = (file.to_path_buf(), text.to_string());
        thread::spawn(move || {
            // Opens once there is somebody who reads.
            while let Ok(mut pipe) = File::options().write(true).open(&file) {
                thread::sleep(by);
                let _ = pipe.write_all(text.as_bytes());
                drop(pipe);
                // The same one would read it twice.
                thread::sleep(by / 4);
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

    /// Such as many folders on a slow network disk.
    #[test]
    fn a_call_that_is_always_slow_answers_the_next_time() {
        let calls = Repeated::default();
        let slow = |number: u32| {
            move || {
                thread::sleep(Duration::from_millis(300));
                number
            }
        };
        let soon = Duration::from_millis(20);
        assert_eq!(calls.lately(soon, slow(1)), Err(NoAnswer));
        // It isn't waited for a second time.
        assert_eq!(calls.lately(soon, slow(2)), Err(NoAnswer));

        thread::sleep(Duration::from_secs(1));
        assert_eq!(calls.lately(soon, slow(3)), Ok(1));
        thread::sleep(Duration::from_secs(1));
        assert_eq!(calls.lately(soon, || 4), Ok(4), "a new one is better");
    }

    /// Who asks like that knows that something has changed.
    #[test]
    fn what_was_begun_before_a_change_never_counts() {
        let calls = Repeated::default();
        let slow = || {
            thread::sleep(Duration::from_millis(300));
            1
        };
        let soon = Duration::from_millis(20);
        assert_eq!(calls.lately(soon, slow), Err(NoAnswer));
        assert_eq!(calls.within(soon, || 2), Err(NoAnswer));
        thread::sleep(Duration::from_secs(1));
        assert_eq!(calls.lately(soon, slow), Err(NoAnswer));
        thread::sleep(Duration::from_secs(1));
        assert_eq!(calls.within(soon, slow), Err(NoAnswer));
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
