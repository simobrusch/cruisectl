//! How far a story is on its way to Jira, and what was tried for it.

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Jira's search doesn't find a new story at once. Before this time has passed,
/// finding nothing proves nothing.
pub const SEARCH_DELAY: SignedDuration = SignedDuration::from_mins(2);

/// How far a draft is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftStage {
    Writing,
    /// Sent, and nobody knows yet whether Jira created the story. Save this
    /// before the request: only then does it survive a crash during it. Such a
    /// draft must not be sent again until Jira was searched for its marks.
    Sent,
    /// Jira answered that it didn't create the story, for this reason. It may be
    /// sent again at once.
    Refused(String),
    /// No search found the story, although it had enough time to show up. Only
    /// possible once [`Draft::may_be_missing`](super::Draft::may_be_missing) says
    /// so; before that, a save leaves the draft at [`DraftStage::Sent`].
    Missing,
}

/// A clock that was wrong can put a try into the future, where it would keep the
/// draft from being settled for years. It counts from now on then.
pub(super) fn until(tries: Vec<Try>, now: Timestamp) -> Vec<Try> {
    let at_most = |one: Try| Try {
        at: one.at.min(now),
        ..one
    };
    tries.into_iter().map(at_most).collect()
}

/// One time that a draft was sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Try {
    pub mark: Uuid,
    pub at: Timestamp,
    /// [`Draft::content`](super::Draft::content) at that time, to tell what the
    /// user typed since.
    pub content: u64,
}
