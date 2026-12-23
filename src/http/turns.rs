//! Decides when the next request may be sent.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{Instant, sleep, timeout};

use super::wait::{LONGEST_ASKED, busy_for, extra};
use crate::ports::PortError;

/// Whoever got no turn in time shouldn't come back at once.
const SHORTEST_LEFT: Duration = Duration::from_secs(2);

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
    pub async fn next(&self) -> Result<SemaphorePermit<'_>, PortError> {
        let turn = async {
            // Nobody closes it, so there is always a permit in the end.
            let permit = self.free.acquire().await.map_err(|_| Duration::ZERO)?;
            self.quiet().await?;
            Ok(permit)
        };
        let waited = timeout(self.patience, turn).await;
        let left = || self.left().max(SHORTEST_LEFT);
        waited.unwrap_or_else(|_| Err(left())).map_err(busy_for)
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
