//! Pipeline runs.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{CheckState, PrId, Sha};

/// A run at its newest attempt. Its logs are a [`Subject`](super::Subject) of
/// their own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Stays the same when the run is started again.
    pub id: u64,
    /// Starts at 1.
    pub attempt: u32,
    /// With its owner, such as `shop/pay`.
    pub repo: String,
    /// The name to show. It can change, and several workflows can share one.
    pub workflow: String,
    /// Only a run of the same repo with the same series can replace this one. Unlike
    /// the name of the workflow, it never changes.
    pub series: String,
    pub branch: String,
    /// The commit that it is about.
    pub head: Sha,
    /// What started it, such as `push` or `workflow_dispatch`.
    pub event: String,
    /// Its page on GitHub.
    pub url: String,
    pub pr: Option<PrId>,
    pub state: RunState,
    /// `None` if nobody has read them. Empty if none has started yet.
    pub jobs: Option<Vec<Job>>,
    pub at: Timestamp,
}

impl Run {
    /// The jobs as far as they were read.
    pub fn known_jobs(&self) -> &[Job] {
        self.jobs.as_deref().unwrap_or_default()
    }
}

/// The state of a run, a job or a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunState {
    Queued,
    Running,
    Passed,
    Failed,
    WaitingForApproval,
    Cancelled,
    /// Nothing of it ran, because of a condition.
    Skipped,
    TimedOut,
    /// Somebody has to do something on GitHub first.
    ActionRequired,
    /// It could not even start, mostly because of a broken workflow file.
    StartupFailure,
    /// It ended, and says itself that this is neither good nor bad.
    Neutral,
    /// GitHub stopped waiting for its end.
    Stale,
    /// A state that cruisectl doesn't know.
    Other,
}

impl RunState {
    /// Whether it is not over, or waits for somebody, as far as anybody knows.
    pub fn may_go_on(self) -> bool {
        matches!(
            self,
            Self::Queued
                | Self::Running
                | Self::WaitingForApproval
                | Self::ActionRequired
                // Nobody knows whether it is over.
                | Self::Other
        )
    }

    /// Whether it ended badly by itself. One that was cancelled proves nothing,
    /// and neither does a state that says nothing about the outcome.
    pub fn has_failed(self) -> bool {
        matches!(self, Self::Failed | Self::TimedOut | Self::StartupFailure)
    }
}

/// A check and a job in the same state look alike.
impl From<CheckState> for RunState {
    fn from(check: CheckState) -> Self {
        match check {
            CheckState::Waiting => Self::Queued,
            CheckState::Running => Self::Running,
            CheckState::Passed => Self::Passed,
            CheckState::Skipped => Self::Skipped,
            CheckState::Neutral => Self::Neutral,
            CheckState::Failed => Self::Failed,
            CheckState::TimedOut => Self::TimedOut,
            CheckState::Cancelled => Self::Cancelled,
            CheckState::ActionRequired => Self::ActionRequired,
            CheckState::StartupFailure => Self::StartupFailure,
            CheckState::AwaitingApproval => Self::WaitingForApproval,
            CheckState::Stale => Self::Stale,
            CheckState::Other => Self::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// Also the ID of its check.
    pub id: u64,
    pub name: String,
    pub state: RunState,
    pub seconds: Option<u32>,
    /// Empty as long as nobody asked for them.
    pub steps: Vec<StepState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepState {
    /// Starts at 1. The log of a step is asked for with it.
    pub number: u32,
    pub name: String,
    pub state: RunState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_that_proves_nothing_is_no_failure() {
        for state in [
            RunState::Neutral,
            RunState::Stale,
            RunState::Other,
            RunState::Cancelled,
            RunState::Skipped,
        ] {
            assert!(
                !state.has_failed() && state != RunState::Passed,
                "{state:?}"
            );
        }
        assert!(RunState::StartupFailure.has_failed());
    }
}
