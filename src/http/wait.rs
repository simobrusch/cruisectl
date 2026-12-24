//! How long to wait when a service is busy.

use std::time::Duration;

use jiff::Timestamp;
use jiff::fmt::rfc2822::DateTimeParser;
use reqwest::header::{DATE, HeaderMap, HeaderName, RETRY_AFTER};

use crate::ports::PortError;

const MOST_TRIES: u32 = 4;
/// If a service asks for more, the caller should know instead of waiting.
pub(super) const LONGEST_ASKED: Duration = Duration::from_secs(10);
const SHORTEST_ASKED: Duration = Duration::from_secs(1);
/// On top of what a service asks for.
const LONGEST_EXTRA: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    TryAfter(Duration),
    GiveUpFor(Duration),
}

/// What to do after this many tries. The service asked for a pause, or it takes
/// the `unasked` one, which only its own client can know.
pub(crate) fn next(tries: u32, asked: Option<Duration>, unasked: Duration) -> Next {
    let pause = asked.unwrap_or(unasked);
    if tries >= MOST_TRIES || pause > LONGEST_ASKED {
        return Next::GiveUpFor(pause);
    }
    Next::TryAfter(match asked {
        Some(asked) => asked + extra(),
        None => pause.mul_f64(0.7 + 0.6 * fastrand::f64()),
    })
}

/// Otherwise all who were refused together would come back together.
pub(super) fn extra() -> Duration {
    LONGEST_EXTRA.mul_f64(fastrand::f64())
}

/// The pause that the service asks for, as a number of seconds or as a time, but
/// at most the longest one that the caller accepts.
pub(crate) fn asked(headers: &HeaderMap, longest: Duration) -> Option<Duration> {
    let text = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    let seconds = if text.starts_with(|c: char| c.is_ascii_digit()) {
        let is_number = text.chars().all(|c| c.is_ascii_digit() || c == '.');
        text.parse().ok().filter(|_| is_number)?
    } else {
        time(headers, RETRY_AFTER)?
            .duration_since(now(headers))
            .as_secs_f64()
    };
    let (shortest, longest) = (SHORTEST_ASKED.as_secs_f64(), longest.as_secs_f64());
    Some(Duration::from_secs_f64(seconds.clamp(shortest, longest)))
}

/// The time of the service. Our own clock may be wrong, so it comes second.
pub(crate) fn now(headers: &HeaderMap) -> Timestamp {
    told(headers).unwrap_or_else(Timestamp::now)
}

/// The time of the service, if it says so.
pub(crate) fn told(headers: &HeaderMap) -> Option<Timestamp> {
    time(headers, DATE)
}

fn time(headers: &HeaderMap, name: HeaderName) -> Option<Timestamp> {
    let text = headers.get(name)?.to_str().ok()?;
    DateTimeParser::new().parse_timestamp(text.trim()).ok()
}

pub(crate) fn busy_for(pause: Duration) -> PortError {
    let until = Timestamp::now() + pause;
    PortError::Busy { until }
}
