//! The steps that others can see on GitHub: what is sent, and what the answer
//! means.

use super::outside::Failure;
use super::shelf::Hub;
use crate::domain::Made;
use crate::domain::work::{Step, StepRecord, Work, Yield};
use crate::ports::{LoopDeed, PortError};
use crate::store::SavedWork;

/// A deed and the login that it is for.
pub(super) struct Asked {
    pub me: String,
    pub deed: LoopDeed,
}

pub(super) enum Answered {
    Done(Yield),
    Failed(Failure),
    /// It may have arrived, or the same may work in a moment. Only a look tells.
    Unclear,
}

/// What to send for this step.
pub(super) async fn ask(
    hub: &Hub,
    saved: &SavedWork,
    record: &StepRecord,
) -> Result<Asked, Failure> {
    let final_failure = |why: &str| Failure {
        why: why.into(),
        again: false,
    };
    let me = saved.beside.me.clone();
    let me = me.ok_or_else(|| final_failure("nobody was logged in to GitHub when it started"))?;
    let deed = hub.outside.script.deed(saved, record).await?;
    if belongs_to(&deed, &saved.work, record) {
        Ok(Asked { me, deed })
    } else {
        let why = "what should be sent to GitHub doesn't belong to this step";
        Err(final_failure(why))
    }
}

/// Whether the deed is about this step, this work and its commit.
fn belongs_to(deed: &LoopDeed, work: &Work, record: &StepRecord) -> bool {
    match (record.step, deed) {
        (Step::Open, LoopDeed::Open { repo, branch, .. }) => {
            *repo == work.repo && *branch == work.branch
        }
        (Step::Describe, LoopDeed::Describe { pr, .. }) => work.pr.as_ref() == Some(pr),
        (Step::AskCopilot, LoopDeed::AskCopilot { pr, head, .. }) => {
            work.pr.as_ref() == Some(pr) && record.before.head.as_ref() == Some(head)
        }
        (
            Step::Rerun { run, attempt },
            LoopDeed::Rerun {
                repo,
                run: their_run,
                attempt: their_attempt,
                ..
            },
        ) => *repo == work.repo && run == *their_run && attempt == *their_attempt,
        _ => false,
    }
}

/// What the answer to the deed means for the step.
pub(super) fn made(record: &StepRecord, repo: &str, answer: Result<Made, PortError>) -> Answered {
    let failed = |error: PortError, again| {
        let why = error.to_string();
        let why = why.trim_end_matches('.').into();
        Answered::Failed(Failure { why, again })
    };
    match answer {
        Ok(made) => result_of(record.step, repo, made).map_or(Answered::Unclear, Answered::Done),
        Err(
            PortError::Offline
            | PortError::Busy { .. }
            | PortError::NotYet(_)
            | PortError::NoAnswer(_)
            | PortError::Other(_),
        ) => Answered::Unclear,
        Err(error @ (PortError::Changed { .. } | PortError::NotSent(_))) => failed(error, true),
        Err(
            error @ (PortError::NotConnected { .. }
            | PortError::Refused(_)
            | PortError::Login { .. }
            | PortError::Choose(_)
            | PortError::NeedsFields(_)),
        ) => failed(error, false),
    }
}

/// `None` if the answer doesn't show that the step is done.
pub(super) fn result_of(step: Step, repo: &str, made: Made) -> Option<Yield> {
    match (step, made) {
        (Step::Open, Made::Opened(pr)) if pr.repo.eq_ignore_ascii_case(repo) => {
            Some(Yield::Opened(pr))
        }
        (Step::Describe | Step::AskCopilot | Step::Rerun { .. }, Made::Done) => {
            Some(Yield::Nothing)
        }
        _ => None,
    }
}
