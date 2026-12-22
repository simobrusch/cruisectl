//! How long to wait when Jira is busy.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use jiff::fmt::rfc2822::DateTimeParser;
use reqwest::header::{DATE, HeaderMap, HeaderName, RETRY_AFTER};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{Instant, sleep, timeout};

use super::web::Reply;
use crate::ports::PortError;

const MOST_TRIES: u32 = 4;
/// If Jira asks for more, the caller should know instead of waiting.
const LONGEST_ASKED: Duration = Duration::from_secs(10);
const SHORTEST_ASKED: Duration = Duration::from_secs(1);
/// On top of what Jira asks for.
const LONGEST_EXTRA: Duration = Duration::from_secs(1);
const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// One answer never stops us for longer, whatever it asks for. If Jira is still
/// busy then, it says so again.
const LONGEST_BUSY: Duration = Duration::from_secs(5 * 60);
/// How long a request may wait before it's sent, for its turn and for pauses.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq)]
pub(super) enum Next {
    TryAfter(Duration),
    GiveUpFor(Duration),
}

/// What to do after this many tries, if Jira asked for this pause or for none.
pub(super) fn next(tries: u32, asked: Option<Duration>) -> Next {
    let doubled = FIRST_PAUSE * 2_u32.saturating_pow(tries - 1);
    let pause = asked.unwrap_or(doubled.min(LONGEST_PAUSE));
    if tries >= MOST_TRIES || pause > LONGEST_ASKED {
        return Next::GiveUpFor(pause);
    }
    Next::TryAfter(match asked {
        Some(asked) => asked + extra(),
        None => pause.mul_f64(0.7 + 0.6 * fastrand::f64()),
    })
}

/// Otherwise all who were refused together would come back together.
fn extra() -> Duration {
    LONGEST_EXTRA.mul_f64(fastrand::f64())
}

/// The pause that Jira asks for, as a number of seconds or as a time.
pub(super) fn asked(headers: &HeaderMap) -> Option<Duration> {
    let text = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    let seconds = if text.starts_with(|c: char| c.is_ascii_digit()) {
        let is_number = text.chars().all(|c| c.is_ascii_digit() || c == '.');
        text.parse().ok().filter(|_| is_number)?
    } else {
        // Our own clock may be wrong, so the one of the answer comes first.
        let now = time(headers, DATE).unwrap_or_else(Timestamp::now);
        time(headers, RETRY_AFTER)?
            .duration_since(now)
            .as_secs_f64()
    };
    let (shortest, longest) = (SHORTEST_ASKED.as_secs_f64(), LONGEST_BUSY.as_secs_f64());
    Some(Duration::from_secs_f64(seconds.clamp(shortest, longest)))
}

fn time(headers: &HeaderMap, name: HeaderName) -> Option<Timestamp> {
    let text = headers.get(name)?.to_str().ok()?;
    DateTimeParser::new().parse_timestamp(text.trim()).ok()
}

/// The pause after a change that Jira refused because it's busy. `None` if it
/// isn't, or if the answer may come from something in between, as a 503 can.
pub(super) fn after_refusal(reply: &Reply) -> Option<Duration> {
    let asked = asked(&reply.headers);
    match reply.status {
        429 => Some(asked.unwrap_or(FIRST_PAUSE)),
        503 => asked,
        _ => None,
    }
}

pub(super) fn busy_for(pause: Duration) -> PortError {
    let until = Timestamp::now() + pause;
    PortError::Busy { until }
}

/// Lets few requests of a client run at once, and none during a pause.
pub(super) struct Turns {
    free: Semaphore,
    pause: Mutex<Option<Instant>>,
}

impl Turns {
    pub fn new(most_at_once: usize) -> Self {
        Self {
            free: Semaphore::new(most_at_once),
            pause: Mutex::default(),
        }
    }

    /// Nobody asks before this pause is over. A success doesn't end it: that
    /// request was sent before the pause, as none is sent during one.
    pub fn pause(&self, reply: &Reply, pause: Duration) {
        let reason = reply.headers.get("RateLimit-Reason");
        // This limit counts for one story, and the others may go on.
        if reason.is_some_and(|reason| reason == "jira-per-issue-on-write") {
            return;
        }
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
        let waited = timeout(PATIENCE, turn).await;
        let left = || self.left().max(FIRST_PAUSE);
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
