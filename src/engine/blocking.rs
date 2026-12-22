//! Calls that block their thread, such as those to the keyring or to Git.

use std::sync::mpsc::channel;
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
    let (sender, result) = channel();
    let thread = thread::Builder::new().spawn(move || {
        // Nobody listens any more once the time is up.
        let _ = sender.send(call());
    });
    thread.map_err(|_| NoAnswer)?;
    result.recv_timeout(limit).map_err(|_| NoAnswer)
}

#[cfg(test)]
mod tests {
    use std::panic::resume_unwind;
    use std::time::Instant;

    use super::*;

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
    fn a_call_that_panics_is_no_answer() {
        let result = within::<()>(Duration::from_secs(30), || resume_unwind(Box::new(1)));
        assert_eq!(result, Err(NoAnswer));
    }
}
