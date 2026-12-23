//! Why a run failed, and the log of a job.

use serde::{Deserialize, Serialize};

use crate::domain::{Finding, LogLine};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// The cause comes first. Empty if no job ever started.
    pub jobs: Vec<FailedJob>,
    /// Whether the workflow file is broken, so that there are no jobs.
    pub is_workflow_broken: bool,
}

impl Failure {
    /// Whether another question would bring nothing new: an attempt that is over
    /// never fails in another way.
    pub fn is_final(&self) -> bool {
        let is_open = |job: &FailedJob| {
            let missing = job.log.missing;
            matches!(missing, Some(NoLog::Failed | NoLog::StillRunning))
        };
        !self.jobs.iter().any(is_open)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedJob {
    pub id: u64,
    pub name: String,
    /// The first step that failed.
    pub step: Option<String>,
    /// Its place in the log is one in `log`.
    pub finding: Option<Finding>,
    pub log: Log,
}

/// Some lines of a log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Log {
    pub lines: Vec<LogLine>,
    /// How many lines come before them. `None` if nobody counted.
    pub before: Option<u64>,
    /// Why lines are missing.
    pub missing: Option<NoLog>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoLog {
    /// GitHub has deleted it.
    Gone,
    /// The job still runs, so only its finished steps are here.
    StillRunning,
    /// Only the end was read.
    TooLarge,
    /// It could not be read this time.
    Failed,
}
