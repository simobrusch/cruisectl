//! Decides when the next request may be sent.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{Instant, sleep, timeout_at};

use super::wait::{LONGEST_ASKED, extra};

/// Whoever got no turn in time shouldn't come back at once.
const SHORTEST_LEFT: Duration = Duration::from_secs(2);

/// Why a request got no turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoTurn {
    /// The service wants no requests for this long.
    Pause(Duration),
    /// Too many of our own requests were first.
    Line,
}

/// Lets few requests of a client run at once, and none during a pause.
pub(crate) struct Turns {
    free: Semaphore,
    patience: Duration,
    pause: Mutex<Option<Instant>>,
}

impl Turns {
    /// `patience` is how long a request may wait before it's sent, for its turn
    /// and for pauses.
    pub fn new(most_at_once: usize, patience: Duration) -> Self {
        Self {
            free: Semaphore::new(most_at_once),
            patience,
            pause: Mutex::default(),
        }
    }

    /// Nobody asks before this pause is over. A success doesn't end it: that
    /// request was sent before the pause, as none is sent during one.
    pub fn pause(&self, pause: Duration) {
        let mut end = self.end();
        *end = (*end).max(Some(Instant::now() + pause));
    }

    /// Waits for a turn, but not for ever. It lasts until the permit is dropped.
    /// The limit counts for each time a request is sent, so a read that is
    /// repeated can wait longer in total.
    pub async fn next(&self) -> Result<SemaphorePermit<'_>, NoTurn> {
        self.next_before(Instant::now() + self.patience).await
    }

    /// The same, for something that has to be sent before this time.
    pub async fn next_before(&self, latest: Instant) -> Result<SemaphorePermit<'_>, NoTurn> {
        let now = Instant::now();
        let turn = async {
            // Nobody closes it, so there is always a permit in the end.
            let permit = self.free.acquire().await.map_err(|_| NoTurn::Line)?;
            self.quiet().await.map_err(NoTurn::Pause)?;
            Ok(permit)
        };
        let waited = if now < latest {
            timeout_at(latest.min(now + self.patience), turn).await.ok()
        } else {
            None
        };
        waited.unwrap_or_else(|| {
            Err(match self.left() {
                Duration::ZERO => NoTurn::Line,
                left => NoTurn::Pause(left.max(SHORTEST_LEFT)),
            })
        })
    }

    /// Waits until the pause is over, or returns how long a long one still is.
    async fn quiet(&self) -> Result<(), Duration> {
        loop {
            match self.left() {
                Duration::ZERO => return Ok(()),
                left if left > LONGEST_ASKED => return Err(left),
                // Afterwards there may be another pause.
                left => sleep(left + extra()).await,
            }
        }
    }

    fn left(&self) -> Duration {
        let end = *self.end();
        end.map_or(Duration::ZERO, |end| {
            end.saturating_duration_since(Instant::now())
        })
    }

    fn end(&self) -> MutexGuard<'_, Option<Instant>> {
        self.pause.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
