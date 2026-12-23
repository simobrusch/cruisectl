//! How long to wait when Jira is busy.

use std::time::Duration;

use reqwest::header::HeaderMap;

use crate::http::wait;
use crate::http::web::Reply;

pub(super) use crate::http::wait::{Next, busy_for};

const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// One answer never stops us for longer, whatever it asks for. If Jira is still
/// busy then, it says so again.
const LONGEST_BUSY: Duration = Duration::from_secs(5 * 60);

/// What to do after this many tries, if Jira asked for this pause or for none.
pub(super) fn next(tries: u32, asked: Option<Duration>) -> Next {
    let doubled = FIRST_PAUSE * 2_u32.saturating_pow(tries - 1);
    wait::next(tries, asked, doubled.min(LONGEST_PAUSE))
}

/// The pause that Jira asks for.
pub(super) fn asked(headers: &HeaderMap) -> Option<Duration> {
    wait::asked(headers, LONGEST_BUSY)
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
