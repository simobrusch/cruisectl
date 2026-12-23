//! The checks of a commit, and which of them count.

use std::collections::BTreeSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Gap;
use crate::clean::clean;

pub use newest::newest;
pub(super) use newest::{Weighed, weigh};

/// A text shows at most this many characters of a name.
const MAX_NAME: usize = 100;

/// The ID of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Sha(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CheckState {
    /// It waits for its turn, not for a person.
    Waiting,
    Running,
    Passed,
    Skipped,
    Neutral,
    Failed,
    TimedOut,
    Cancelled,
    ActionRequired,
    StartupFailure,
    /// Somebody has to approve its deployment.
    AwaitingApproval,
    /// GitHub gave up waiting for the result.
    Stale,
    /// A state that cruisectl doesn't know.
    Other,
}

/// Whether a merge needs the check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Need {
    Required,
    Optional,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// Only to show it: two workflow files can have the same name.
    pub workflow: Option<String>,
    pub workflow_id: Option<u64>,
    pub event: Option<String>,
    /// The pull request that the run was started for. `None` if it is unknown,
    /// or if there is none, as after a push. GitHub doesn't name it for a fork.
    /// The reader fills it in then, if exactly one open pull request has the
    /// repo, the branch and the commit that the run was started for.
    pub pr: Option<u32>,
    /// GitHub's ID of the app that reports the check.
    pub app: Option<u64>,
    /// The workflow run that it belongs to; a newer run has a higher number.
    pub run: Option<u64>,
    pub attempt: Option<u32>,
    pub state: CheckState,
    pub need: Need,
    pub job: Option<u64>,
    pub url: Option<String>,
    /// When it started.
    pub at: Option<Timestamp>,
}

/// A check that the rules of the repo require.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Required {
    pub name: String,
    /// The only app whose check counts. `None` if any app will do.
    pub app: Option<u64>,
}

/// What a state means for us, from the best to the most doubtful.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Outcome {
    Passed,
    /// It counts as passed for GitHub, but proves nothing.
    NothingToDo,
    Failed,
    Unfinished,
    Stale,
    NeedsApproval,
    Unclear,
}

impl CheckState {
    /// Whether nothing more will come. GitHub also says "action required" about
    /// a run that waits for an approval.
    pub(super) fn is_finished(self) -> bool {
        self != Self::ActionRequired && self.outcome() <= Outcome::Failed
    }

    pub(super) fn outcome(self) -> Outcome {
        match self {
            Self::Passed => Outcome::Passed,
            Self::Skipped | Self::Neutral => Outcome::NothingToDo,
            Self::Failed
            | Self::TimedOut
            | Self::Cancelled
            | Self::ActionRequired
            | Self::StartupFailure => Outcome::Failed,
            Self::Waiting | Self::Running => Outcome::Unfinished,
            Self::Stale => Outcome::Stale,
            Self::AwaitingApproval => Outcome::NeedsApproval,
            Self::Other => Outcome::Unclear,
        }
    }
}

/// Whether a required check is in the list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Presence {
    There,
    /// There is one with that name, but maybe from the wrong app.
    AppUnknown,
    Missing,
}

impl Required {
    /// `None` if the app of the check is unknown and matters.
    pub(super) fn is_met_by(&self, check: &Check) -> Option<bool> {
        match (self.app, check.app) {
            _ if self.name != check.name => Some(false),
            (None, _) => Some(true),
            (Some(_), None) => None,
            (Some(wanted), Some(app)) => Some(wanted == app),
        }
    }

    pub(super) fn presence(&self, checks: &[Check]) -> Presence {
        let answers = || checks.iter().map(|check| self.is_met_by(check));
        if answers().any(|met| met == Some(true)) {
            Presence::There
        } else if answers().any(|met| met.is_none()) {
            Presence::AppUnknown
        } else {
            Presence::Missing
        }
    }
}

/// Whether a check that may still count ended in another way than well, or not
/// yet.
pub(super) fn has_open(checks: &[Check]) -> bool {
    let checks = newest(checks.to_vec());
    let is_fine = |check: &Check| {
        let outcome = check.state.outcome();
        matches!(outcome, Outcome::Passed | Outcome::NothingToDo)
    };
    !checks.iter().all(is_fine)
}

/// Whether something that we can't see is really not there.
pub(super) fn has_read_all(gaps: &[Gap]) -> bool {
    !gaps.iter().any(|gap| {
        matches!(
            gap,
            Gap::NotReadYet
                | Gap::ChecksNotReadable
                | Gap::SourceFailed(_)
                | Gap::MoreThanWeRead(_)
        )
    })
}

/// Sorted by importance, which is the order of the variants, and each one once.
pub(super) fn in_order<T: Ord>(reasons: impl IntoIterator<Item = T>) -> Vec<T> {
    let sorted: BTreeSet<T> = reasons.into_iter().collect();
    sorted.into_iter().collect()
}

/// A name from outside for a text: safe, short and with clear ends.
pub(super) fn quoted(name: &str) -> String {
    let name = clean(name).replace('"', "'");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match name.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("\"{}…\"", &name[..end]),
        None if name.is_empty() => "without a name".into(),
        None => format!("\"{name}\""),
    }
}

mod newest;

#[cfg(test)]
mod newest_tests;
#[cfg(test)]
pub(super) mod tests;
