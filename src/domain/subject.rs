//! What is only read from GitHub while somebody looks at it, since it can be
//! long. It is never part of a snapshot and never saved.
//!
//! All texts are safe to show, unless a field says otherwise.

use serde::{Deserialize, Serialize};

use super::{Input, PrId};

mod changes;
mod failure;
mod plan;
mod talk;

pub use changes::{ChangeBody, ChangeKind, Changes, FileChange};
pub use failure::{FailedJob, FailedStep, Failure, Log, NoJobs, NoLog};
pub use plan::{MergeMethod, MergePlan, MergeWay, NewPr};
pub use talk::{Remark, Talk, Thread, ThreadId, ThreadKind, ThreadRights};

/// What somebody looks at.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Subject {
    Changes(PrId),
    Talk(PrId),
    MergePlan(PrId),
    NewPr {
        repo: String,
        branch: String,
    },
    Failure {
        repo: String,
        run: u64,
        attempt: u32,
    },
    Log {
        repo: String,
        run: u64,
        job: u64,
        /// Only this step, by its number. `None` is the whole job.
        step: Option<u32>,
    },
    Workflows {
        repo: String,
    },
    Inputs {
        repo: String,
        workflow: u64,
        branch: String,
    },
    Deployments {
        repo: String,
        run: u64,
    },
}

/// The answer to the [`Subject`] of the same name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    Changes(Changes),
    Talk(Talk),
    MergePlan(MergePlan),
    NewPr(NewPr),
    Failure(Failure),
    Log(Log),
    Workflows(Workflows),
    Inputs(Inputs),
    Deployments(Deployments),
}

/// The workflows that can be started by hand, as far as that is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflows {
    pub workflows: Vec<Workflow>,
    /// Whether there are more than we read.
    pub is_cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    /// Such as `.github/workflows/ci.yml`.
    pub path: String,
}

/// What a workflow asks for at its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inputs {
    /// `None` if it can't be started by hand from this branch.
    pub inputs: Option<Vec<Input>>,
}

/// What a run waits for before it goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployments {
    pub waiting: Vec<Deployment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    pub environment: u64,
    pub name: String,
    /// `None` if it is unknown.
    pub may_approve: Option<bool>,
    /// The people or teams who can approve it. Without any, it waits for a timer
    /// or for something outside GitHub.
    pub reviewers: Vec<String>,
    /// The minutes that the environment always waits.
    pub wait_minutes: u32,
}
