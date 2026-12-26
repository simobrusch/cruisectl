//! The steps that others can see on GitHub: what is sent, and what the answer
//! means.

use super::outside::Failure;
use super::shelf::Hub;
use crate::clean::clean;
use crate::domain::Made;
use crate::domain::work::{Found, Step, StepRecord, Work, Yield};
use crate::ports::{LoopDeed, PortError};
use crate::store::SavedWork;

const CHANGED_TOO: &str = "Somebody may have changed the description of the pull request just when \
     cruisectl did, and that change would be gone. Look at \"edited\" above it on GitHub.";

const TITLE_TOO: &str = "Somebody may have changed the title of the pull request just when \
     cruisectl did, and that change would be gone. Look at its history on GitHub.";

/// A deed and the login that it is for.
pub(super) struct Asked {
    pub me: String,
    pub deed: LoopDeed,
}

pub(super) enum Answered {
    Done(Yield),
    Failed(Failure),
    /// A person changed what this would replace, so nothing was changed. The text is for the
    /// user, who doesn't have to do anything.
    Theirs(String),
    /// It surely changed nothing, and the same may work in a moment.
    NotSent,
    /// It may have arrived. Only a look tells.
    Unclear,
}

/// The login that the work began with. It acts for no other one.
pub(super) fn me(saved: &SavedWork) -> Result<String, Failure> {
    saved.beside.me.clone().ok_or_else(|| Failure {
        why: "nobody knows which GitHub login it began with. Drop it and hand the story over again"
            .into(),
        again: false,
    })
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
    let me = me(saved)?;
    let deed = hub.outside.script.deed(saved, record).await?;
    if belongs_to(&deed, &saved.work, record) {
        Ok(Asked { me, deed })
    } else {
        let why = "what should be sent to GitHub doesn't belong to this step";
        Err(final_failure(why))
    }
}

/// Fails unless cruisectl still has the login that the work began with. Git has a login of
/// its own, which nobody can ask for its name, but whoever changes one often changes both.
pub(super) async fn same_login(hub: &Hub, saved: &SavedWork) -> Result<(), Failure> {
    let me = me(saved)?;
    let about = hub.outside.github.about_repo(&saved.work.repo).await;
    let now = about.map_err(|error| github_failed(&error))?.me;
    if now.id == me {
        return Ok(());
    }
    Err(Failure {
        why: format!(
            "you are logged in to GitHub as {} now, and somebody else started this. Log in as \
             before",
            clean(&now.name)
        ),
        again: false,
    })
}

/// Whether the deed is about this step, this work and its commit.
fn belongs_to(deed: &LoopDeed, work: &Work, record: &StepRecord) -> bool {
    match (record.step, deed) {
        (Step::Open, LoopDeed::Open { repo, branch, .. }) => {
            *repo == work.repo && *branch == work.branch
        }
        (Step::Describe, LoopDeed::Describe { pr, .. })
        | (Step::Retitle, LoopDeed::Retitle { pr, .. }) => work.pr.as_ref() == Some(pr),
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
        Err(PortError::Offline | PortError::Busy { .. } | PortError::NotYet(_)) => {
            Answered::NotSent
        }
        Err(PortError::NoAnswer(_) | PortError::Other(_)) => Answered::Unclear,
        Err(PortError::Theirs(why)) => Answered::Theirs(clean(&why)),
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
        PortError::NotSent(_) | PortError::Refused(_) | PortError::Theirs(_) => true,
        PortError::NotConnected { .. }
        | PortError::Login { .. }
        | PortError::Choose(_)
        | PortError::NeedsFields(_) => false,
    };
    let why = reason(error);
    Found::Failed { why, again }
}

/// Something that had to be read from GitHub before a step. Nothing was sent.
pub(super) fn github_failed(error: &PortError) -> Failure {
    match no_look(error) {
        Found::Failed { why, again } => Failure { why, again },
        _ => Failure {
            why: reason(error),
            again: true,
        },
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
        (Step::Describe | Step::Retitle | Step::AskCopilot | Step::Rerun { .. }, Made::Done) => {
            Some(Yield::Nothing)
        }
        (Step::Describe, Made::DoneOver) => Some(Yield::Noted(CHANGED_TOO.into())),
        (Step::Retitle, Made::DoneOver) => Some(Yield::Noted(TITLE_TOO.into())),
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

    fn answered(error: PortError) -> Answered {
        made(&record(Step::Describe), REPO, Err(error))
    }

    /// Whether another try may help, or `None` if it isn't a failure.
    fn fails(error: PortError) -> Option<bool> {
        match answered(error) {
            Answered::Failed(failure) => Some(failure.again),
            Answered::Unclear | Answered::NotSent => None,
            Answered::Done(_) | Answered::Theirs(_) => panic!("an error is no success"),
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
        let theirs = answered(PortError::Theirs(text()));
        assert!(matches!(theirs, Answered::Theirs(why) if why == "It says no."));
    }

    /// Nobody has to look for what never went out.
    #[test]
    fn only_a_lost_answer_leaves_open_whether_it_arrived() {
        let text = || "It says no.".to_string();
        for error in [
            PortError::Offline,
            PortError::Busy { until: at(9) },
            PortError::NotYet(text()),
        ] {
            let answer = answered(error.clone());
            assert!(matches!(answer, Answered::NotSent), "{error:?}");
        }
        for error in [PortError::NoAnswer(text()), PortError::Other(text())] {
            let answer = answered(error.clone());
            assert!(matches!(answer, Answered::Unclear), "{error:?}");
        }
    }

    /// The user has to hear it, since a change of somebody else can be gone.
    #[test]
    fn a_description_that_changed_at_the_same_moment_is_done_with_a_word() {
        let done = |step| result_of(step, REPO, Made::DoneOver);
        assert_eq!(done(Step::Describe), Some(Yield::Noted(CHANGED_TOO.into())));
        assert_eq!(done(Step::Retitle), Some(Yield::Noted(TITLE_TOO.into())));
        assert_eq!(done(Step::AskCopilot), None);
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
        let retitle = |number| LoopDeed::Retitle {
            pr: pr_id(number),
            title: "feat: pay".into(),
            was: "Pay".into(),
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
            (Step::Retitle, retitle(1), true),
            (Step::Retitle, retitle(2), false),
            (Step::Retitle, describe(1), false),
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
