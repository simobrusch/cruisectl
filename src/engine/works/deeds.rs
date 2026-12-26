//! The steps that others can see on GitHub: what is sent, and what the answer
//! means.

use super::outside::{Failure, NoJob};
use super::shelf::Hub;
use crate::clean::clean;
use crate::domain::Made;
use crate::domain::work::{Found, Step, StepRecord, Work, Yield};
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
        let why = reason(&error);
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
        // Another login is one of many reasons not to send it. The next look finds
        // that out, and asks.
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

/// What a look means that couldn't be made. Only what surely stays until the user
/// does something is asked at once.
pub(super) fn no_look(error: &PortError) -> Found {
    let again = match error {
        PortError::Offline
        | PortError::Busy { .. }
        | PortError::NotYet(_)
        | PortError::NoAnswer(_)
        | PortError::Changed { .. }
        | PortError::Other(_) => return Found::Unclear,
        // Also a full line of requests, or no way to GitHub for a moment.
        PortError::NotSent(_) | PortError::Refused(_) => true,
        PortError::NotConnected { .. }
        | PortError::Login { .. }
        | PortError::Choose(_)
        | PortError::NeedsFields(_) => false,
    };
    let why = reason(error);
    Found::Failed { why, again }
}

/// Why an agent can't be told what it needs from GitHub.
pub(super) fn no_job(error: &PortError) -> NoJob {
    let failed = |again| {
        let why = reason(error);
        NoJob::Failed(Failure { why, again })
    };
    match (error, no_look(error)) {
        (PortError::Refused(_), _) => failed(true),
        (_, Found::Failed { again: false, .. }) => failed(false),
        _ => NoJob::Unreachable,
    }
}

/// As a part of a longer text, and safe to show.
fn reason(error: &PortError) -> String {
    clean(error.to_string().trim_end_matches('.'))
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

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::domain::fixtures::{at, key, pr_id};
    use crate::domain::work::{Before, WorkId};
    use crate::domain::{Effort, PartHash, PrId, RerunWhat, Sha};
    use crate::ports::LoginProblem;

    const REPO: &str = "shop/pay";

    fn record(step: Step) -> StepRecord {
        StepRecord {
            id: Uuid::nil(),
            step,
            attempt: 1,
            before: Before {
                head: Some(Sha("c1".into())),
                ..Before::default()
            },
            began: at(1),
            is_left: false,
            is_stopped: false,
            is_counted: false,
            is_gone: false,
            why: None,
        }
    }

    /// Whether another try may help, or `None` if only a look can tell.
    fn fails(error: PortError) -> Option<bool> {
        match made(&record(Step::Describe), REPO, Err(error)) {
            Answered::Failed(failure) => Some(failure.again),
            Answered::Unclear => None,
            Answered::Done(_) => panic!("an error is no success"),
        }
    }

    #[test]
    fn only_a_clear_no_is_a_failure() {
        let text = || "It says no.".to_string();
        let unclear = [
            PortError::Offline,
            PortError::Busy { until: at(9) },
            PortError::NotYet(text()),
            PortError::NoAnswer(text()),
            PortError::Other(text()),
        ];
        for error in unclear {
            assert_eq!(fails(error.clone()), None, "{error:?}");
        }
        for error in [
            PortError::Changed { now: text() },
            PortError::NotSent(text()),
        ] {
            assert_eq!(fails(error.clone()), Some(true), "{error:?}");
        }
        let login = PortError::Login {
            problem: LoginProblem::Rejected,
            text: text(),
        };
        for error in [login, PortError::Refused(text())] {
            assert_eq!(fails(error.clone()), Some(false), "{error:?}");
        }
    }

    #[test]
    fn a_look_asks_at_once_if_only_the_user_can_help() {
        let text = || "It says no.".to_string();
        let login = PortError::Login {
            problem: LoginProblem::Rejected,
            text: text(),
        };
        let not_connected = PortError::NotConnected {
            service: "GitHub",
            next: String::new(),
        };
        let asks = |error: &PortError| match no_look(error) {
            Found::Failed { again, .. } => Some(!again),
            _ => None,
        };
        for error in [
            login,
            not_connected,
            PortError::Choose(Vec::new()),
            PortError::NeedsFields(Vec::new()),
        ] {
            assert_eq!(asks(&error), Some(true), "{error:?}");
        }
        // GitHub can also be out of reach for a moment, so the reason is kept for
        // later.
        for error in [PortError::Refused(text()), PortError::NotSent(text())] {
            let why = "It says no".into();
            let again = true;
            let expected = Found::Failed { why, again };
            assert_eq!(no_look(&error), expected, "{error:?}");
        }
        for error in [
            PortError::Offline,
            PortError::Busy { until: at(9) },
            PortError::NoAnswer(text()),
        ] {
            assert_eq!(no_look(&error), Found::Unclear, "{error:?}");
        }
    }

    /// GitHub also refuses if it is in trouble, so the user isn't asked at the first one.
    #[test]
    fn an_agent_waits_for_github_or_the_step_is_tried_again() {
        let text = || "It says no.".to_string();
        let login = PortError::Login {
            problem: LoginProblem::Rejected,
            text: text(),
        };
        for (error, expected) in [
            (PortError::Refused(text()), Some(true)),
            (login, Some(false)),
            (PortError::Offline, None),
            (PortError::NoAnswer(text()), None),
            (PortError::NotSent(text()), None),
        ] {
            let again = match no_job(&error) {
                NoJob::Failed(failure) => Some(failure.again),
                NoJob::Unreachable => None,
                _ => panic!("{error:?}"),
            };
            assert_eq!(again, expected, "{error:?}");
        }
    }

    /// Or the work would go on with something that it never got.
    #[test]
    fn an_answer_to_something_else_proves_nothing() {
        let elsewhere = PrId {
            repo: "shop/web".into(),
            number: 1,
        };
        let result = |step, made| result_of(step, REPO, made);
        assert_eq!(result(Step::Open, Made::Opened(elsewhere)), None);
        assert_eq!(result(Step::Open, Made::Done), None);
        assert_eq!(result(Step::Describe, Made::Queued), None);
        assert_eq!(result(Step::Push, Made::Done), None);
        let opened = result(Step::Open, Made::Opened(pr_id(1)));
        assert_eq!(opened, Some(Yield::Opened(pr_id(1))));
    }

    fn work() -> Work {
        let id = WorkId(Uuid::nil());
        let branch = "feat/pay-1".into();
        Work {
            pr: Some(pr_id(1)),
            ..Work::new(id, key("PAY-1"), REPO.into(), branch, at(1))
        }
    }

    #[test]
    fn a_deed_for_something_else_does_not_belong_to_the_step() {
        let open = |repo: &str, branch: &str| LoopDeed::Open {
            repo: repo.into(),
            branch: branch.into(),
            base: "main".into(),
            title: String::new(),
            body: String::new(),
        };
        let copilot = |number, head: &str| LoopDeed::AskCopilot {
            pr: pr_id(number),
            head: Sha(head.into()),
            effort: Effort::Lite,
        };
        let describe = |number| LoopDeed::Describe {
            pr: pr_id(number),
            part: String::new(),
            was: PartHash(None),
        };
        let rerun = |repo: &str, run, attempt| LoopDeed::Rerun {
            repo: repo.into(),
            run,
            attempt,
            what: RerunWhat::All,
        };
        let again = Step::Rerun { run: 5, attempt: 1 };
        let cases = [
            (Step::Open, open(REPO, "feat/pay-1"), true),
            (Step::Open, open("shop/web", "feat/pay-1"), false),
            (Step::Open, open(REPO, "main"), false),
            (Step::Open, describe(1), false),
            (Step::AskCopilot, copilot(1, "c1"), true),
            (Step::AskCopilot, copilot(2, "c1"), false),
            (Step::AskCopilot, copilot(1, "c2"), false),
            (Step::Describe, describe(1), true),
            (Step::Describe, describe(2), false),
            (again, rerun(REPO, 5, 1), true),
            (again, rerun("shop/web", 5, 1), false),
            (again, rerun(REPO, 6, 1), false),
            (again, rerun(REPO, 5, 2), false),
            (Step::Push, describe(1), false),
        ];
        for (nth, (step, deed, belongs)) in cases.into_iter().enumerate() {
            let does = belongs_to(&deed, &work(), &record(step));
            assert_eq!(does, belongs, "case {nth}: {deed:?} for {step:?}");
        }
    }
}
