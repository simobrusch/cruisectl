//! Runs and jobs as GitHub describes them.

use jiff::Timestamp;
use serde::Deserialize;

use crate::domain::{Job, Run, RunState, Sha, StepState};

/// Git allows no space in the name of a branch, so neither of these can be one.
const NO_BRANCH: &str = "no branch";
/// The owner of a fork that is gone.
const UNKNOWN: &str = "unknown";

#[derive(Debug, Deserialize)]
pub struct RawRun {
    pub id: u64,
    pub workflow_id: u64,
    name: Option<String>,
    path: String,
    head_branch: Option<String>,
    head_sha: String,
    #[serde(default = "first")]
    pub run_attempt: u32,
    event: String,
    status: Option<String>,
    conclusion: Option<String>,
    html_url: String,
    created_at: Timestamp,
    /// When this attempt started.
    run_started_at: Option<Timestamp>,
    pub updated_at: Timestamp,
    repository: Place,
    /// `None` if the fork that it comes from is gone.
    head_repository: Option<Place>,
}

#[derive(Debug, Deserialize)]
struct Place {
    id: u64,
    full_name: String,
}

fn first() -> u32 {
    1
}

impl RawRun {
    /// The name that the workflow gives itself, or else that of its file.
    pub fn workflow(&self) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let is_name = !name.trim().is_empty() && name != self.path;
        if is_name { name } else { self.file() }.into()
    }

    pub fn file(&self) -> &str {
        // Behind the sign comes the branch that the file is from.
        let path = self.path.split('@').next().unwrap_or_default();
        path.rsplit('/').next().unwrap_or(path)
    }

    /// The branch, with its owner if it is one of a fork: a fork has a `main` too.
    fn branch(&self) -> String {
        let branch = self.head_branch.as_deref().unwrap_or(NO_BRANCH);
        match &self.head_repository {
            Some(place) if place.id == self.repository.id => branch.into(),
            Some(place) => {
                let owner = place.full_name.split('/').next().unwrap_or(UNKNOWN);
                format!("{owner}:{branch}")
            }
            None => format!("{UNKNOWN}:{branch}"),
        }
    }

    /// The run in the repo that was asked for, without its jobs.
    pub fn to_run(&self, repo: &str, workflow: String) -> Run {
        Run {
            id: self.id,
            attempt: self.run_attempt,
            repo: repo.into(),
            workflow,
            branch: self.branch(),
            head: Sha(self.head_sha.clone()),
            event: self.event.clone(),
            url: self.html_url.clone(),
            pr: None,
            state: state(self.status.as_deref(), self.conclusion.as_deref()),
            jobs: None,
            at: self.run_started_at.unwrap_or(self.created_at),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct RawJob {
    id: u64,
    name: String,
    pub run_attempt: Option<u32>,
    status: Option<String>,
    conclusion: Option<String>,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
    #[serde(default)]
    steps: Vec<RawStep>,
}

#[derive(Debug, Deserialize)]
struct RawStep {
    number: u32,
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
}

impl RawJob {
    pub fn to_job(&self, with_steps: bool) -> Job {
        let state = state(self.status.as_deref(), self.conclusion.as_deref());
        let steps = self.steps.iter().filter(|_| with_steps);
        Job {
            id: self.id,
            name: self.name.clone(),
            state,
            seconds: self.seconds(state),
            steps: steps.map(RawStep::to_step).collect(),
        }
    }

    /// Only of a job that came to an end by itself. For all others, their state says
    /// more, and GitHub gives times even for those that never started.
    fn seconds(&self, state: RunState) -> Option<u32> {
        if !matches!(state, RunState::Passed | RunState::Failed) {
            return None;
        }
        let took = self.completed_at?.duration_since(self.started_at?);
        u32::try_from(took.as_secs()).ok()
    }
}

impl RawStep {
    fn to_step(&self) -> StepState {
        StepState {
            number: self.number,
            name: self.name.clone(),
            state: state(self.status.as_deref(), self.conclusion.as_deref()),
        }
    }
}

/// Runs, jobs and steps use the same words.
fn state(status: Option<&str>, conclusion: Option<&str>) -> RunState {
    match (status, conclusion) {
        (Some("queued" | "requested" | "pending"), _) => RunState::Queued,
        (Some("in_progress"), _) => RunState::Running,
        (Some("waiting"), _) => RunState::WaitingForApproval,
        (Some("completed"), Some(conclusion)) => match conclusion {
            "success" => RunState::Passed,
            "failure" => RunState::Failed,
            "cancelled" => RunState::Cancelled,
            "skipped" => RunState::Skipped,
            "timed_out" => RunState::TimedOut,
            "action_required" => RunState::ActionRequired,
            "startup_failure" => RunState::StartupFailure,
            "neutral" => RunState::Neutral,
            "stale" => RunState::Stale,
            _ => RunState::Other,
        },
        _ => RunState::Other,
    }
}
