//! Pipeline runs.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::PrId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: u64,
    pub repo: String,
    pub workflow: String,
    pub branch: String,
    pub pr: Option<PrId>,
    pub state: RunState,
    pub jobs: Vec<Job>,
    pub at: Timestamp,
    pub log_excerpt: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunState {
    Queued,
    Running,
    Passed,
    Failed,
    WaitingForApproval,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub name: String,
    pub state: RunState,
    pub seconds: Option<u32>,
}
