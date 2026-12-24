//! How long a change may take.

use std::time::Duration;

use tokio::time::{Instant, timeout_at};

use crate::ports::{CHANGE_LIMIT, PortError};

/// For everything that one change needs, also to connect. The caller must not give up before we do:
/// it would have to say that nobody knows what happened.
const WHOLE: Duration = Duration::from_secs(18);
/// A change is only sent while this much time is left for its answer.
const FOR_THE_ANSWER: Duration = Duration::from_secs(5);
const _: () = assert!(WHOLE.as_secs() < CHANGE_LIMIT.as_secs());

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limit {
    end: Instant,
}

impl Limit {
    /// The change begins now.
    pub fn start() -> Self {
        let end = Instant::now() + WHOLE;
        Self { end }
    }

    /// Does what comes before a request that changes something. If it fails or
    /// takes too long, that request isn't sent, and the error says so.
    pub async fn prepare<T>(
        self,
        work: impl Future<Output = Result<T, PortError>>,
    ) -> Result<T, PortError> {
        let done = timeout_at(self.last_start(), work).await;
        done.unwrap_or_else(|_| Err(too_slow())).map_err(not_sent)
    }

    /// Later, there isn't enough time left for the answer to a change.
    pub fn last_start(self) -> Instant {
        self.end - FOR_THE_ANSWER
    }

    /// Looks at what the change did. `None` if there is no time for it.
    pub async fn check<T>(self, work: impl Future<Output = T>) -> Option<T> {
        timeout_at(self.end, work).await.ok()
    }

    pub fn left(self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }
}

/// The time can also have gone by in our own line, so this doesn't blame Jira.
fn too_slow() -> PortError {
    PortError::NotSent("This took too long. Try again later.".into())
}

/// These two would mean that nobody knows what became of the change.
fn not_sent(error: PortError) -> PortError {
    match error {
        PortError::NoAnswer(why) | PortError::Other(why) => PortError::NotSent(why),
        error => error,
    }
}
