//! What the coding agents are doing.

use jiff::Timestamp;
use uuid::Uuid;

use super::{REPO, ago, key};
use crate::domain::{Session, SessionState};

const RATE_LIMIT: &str = "\
I'll add the limiter as middleware so every
route gets it.

● Edit  src/http/limit.rs
  + pub struct RateLimit {
  +     per_minute: u32,
  + }

● Run   cargo test limit
  running 6 tests...
";

const DATE_PARSING: &str = "\
CI failed: parse_date_utc
expected 2026-03-29T01:00
got      2026-03-29T02:00

The test crosses the change to summer time.
I'll convert to UTC before comparing.

● Edit  src/date.rs
● Run   cargo test date
";

const WEBHOOKS: &str = "\
I found an existing alert channel in alerts.rs and
used that, as Priya asked in the story.

● Edit  src/webhook/retry.rs
● Run   cargo test webhook
  18 passed
● Commit  Retry failed webhooks

Finished. Waiting for your check.
";

pub(in crate::demo) fn sessions(now: Timestamp) -> Vec<Session> {
    let session = |number: u32, agent: &str, state, minutes, output: &str| Session {
        // A fixed id, so the demo is the same every time.
        id: Uuid::from_u128(number.into()),
        account: None,
        story: key(number),
        repo: REPO.into(),
        agent: agent.into(),
        state,
        since: ago(now, minutes),
        output: output.into(),
        notes: Vec::new(),
        can_resume: false,
    };
    vec![
        session(151, "claude", SessionState::Working, 12, RATE_LIMIT),
        session(148, "copilot", SessionState::Working, 4, DATE_PARSING),
        session(142, "claude", SessionState::Finished, 35, WEBHOOKS),
    ]
}
