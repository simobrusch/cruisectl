//! Waiting for others who change drafts. On a slow disk many short turns take
//! long together, and that is no reason to give up.

use std::fs::File;
use std::ops::Deref;
use std::time::{Duration, Instant, SystemTime};

/// Whoever has the lock writes one file. If that takes longer, something hangs.
/// The engine stops waiting for a save a little later.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);

/// Ends once the same turn of somebody else has lasted too long.
pub(super) struct Wait {
    patience: Duration,
    /// The turn that was seen last, and since when.
    turn: Option<SystemTime>,
    since: Instant,
}

impl Wait {
    pub fn new(patience: Duration, now: Instant) -> Self {
        Self {
            patience,
            turn: None,
            since: now,
        }
    }

    /// `turn` is when somebody got the lock last, if that is known.
    pub fn is_over(&mut self, turn: Option<SystemTime>, now: Instant) -> bool {
        if turn.is_some() && turn != self.turn {
            (self.turn, self.since) = (turn, now);
        }
        now.duration_since(self.since) >= self.patience
    }
}

/// The right to change drafts, as long as this lives.
#[derive(Debug)]
pub(super) struct Lock(pub File);

impl Deref for Lock {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

/// Closing the file isn't enough: a program that another thread is just starting
/// has it open too, for a moment.
impl Drop for Lock {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!("could not release the drafts: {}", error.kind());
        }
    }
}

/// Tells those who wait that somebody has the lock now.
pub(super) fn show_turn(lock: &File) {
    if let Err(error) = lock.set_modified(SystemTime::now()) {
        // They only give up earlier.
        tracing::warn!("could not show whose turn it is: {}", error.kind());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_turn_that_lasts_too_long_ends_the_wait() {
        let start = Instant::now();
        let second = |x: u64| Duration::from_secs(x);
        let turn = |x: u64| Some(SystemTime::UNIX_EPOCH + second(x));
        let mut wait = Wait::new(second(10), start);

        // Others go on changing drafts, for a minute.
        for now in 0..60 {
            assert!(!wait.is_over(turn(now / 9), start + second(now)), "{now}");
        }
        // The last turn began at 54.
        assert!(!wait.is_over(turn(6), start + second(63)));
        assert!(wait.is_over(turn(6), start + second(64)));
    }

    #[test]
    fn without_a_known_turn_the_wait_ends_too() {
        let start = Instant::now();
        let mut wait = Wait::new(Duration::from_secs(10), start);

        assert!(!wait.is_over(None, start + Duration::from_secs(9)));
        assert!(wait.is_over(None, start + Duration::from_secs(10)));
    }
}
