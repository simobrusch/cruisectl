//! Works of agents, for the messages and for the saved rows.

use super::{account, at, key, pr_id, sha};
use crate::domain::work::*;
use crate::domain::{Gap, Readiness, ReadyAnswer, RemarkId, Reviewer, StoryKey};
use uuid::Uuid;

/// Fails to compile when a variant is added. Then add it to [`work_requests`].
const _: fn(WorkRequest, UserWish) = |request, wish| {
    match request {
        WorkRequest::Start(_) | WorkRequest::Move { .. } | WorkRequest::Tell { .. } => {}
    }
    match wish {
        UserWish::Pause
        | UserWish::Go
        | UserWish::CheckAgain
        | UserWish::GoAs(_)
        | UserWish::TakeOver
        | UserWish::HandBack
        | UserWish::Accept { .. }
        | UserWish::Decide { .. }
        | UserWish::Undo
        | UserWish::SendBack(_)
        | UserWish::Drop => {}
    }
};

pub fn conversation() -> Conversation {
    Conversation {
        id: Uuid::from_u128(77),
        is_started: true,
    }
}

pub fn wish() -> Open {
    Open::Wish {
        id: OrderId(1),
        text: "Also for Visa".into(),
    }
}

pub fn undo() -> Open {
    Open::Undo {
        id: OrderId(2),
        check: WeakId("w1".into()),
    }
}

pub fn points() -> Vec<Open> {
    vec![
        wish(),
        undo(),
        Open::Check {
            name: "build".into(),
            run: Some(5),
            job: None,
        },
        Open::Remark(RemarkId("IC_1".into())),
        Open::Finding(FindingId("f1".into())),
        Open::Conflict(vec!["a.rs".into()]),
        Open::Weakened(WeakId("w2".into())),
    ]
}

pub fn spent() -> Spent {
    Spent {
        seconds: 9,
        turns: Some(2),
        tokens: Some(3),
        micro_dollars: Some(4),
        is_price_complete: false,
    }
}

fn left_over() -> LeftOver {
    LeftOver {
        orders: points(),
        done: vec![wish()],
        commit: Some(sha()),
        change: Change::Yes,
        is_incomplete: false,
    }
}

pub fn holds() -> Vec<Hold> {
    let left = left_over();
    let needs = [
        Need::StepFailed {
            step: Step::Push,
            why: "no".into(),
        },
        Need::Stalled(Step::Plan),
        Need::StepLimit {
            step: Step::Build,
            kind: LimitKind::Turns,
        },
        Need::UsageLimit,
        Need::Login("claude /login".into()),
        Need::GaveUp("I can't".into()),
        Need::StepUnclear(Step::Open),
        Need::TestsRed,
        Need::NoChange,
        Need::WorkLimit(LimitKind::Price),
        Need::RoundsUsed(points()),
        Need::NoProgress {
            sign: Standstill::OldTree,
            open: points(),
        },
        Need::RerunsUsed { run: 5 },
        Need::MergesUsed,
        Need::ReviewsUsed,
        Need::Disputed(points()),
        Need::NotFinished {
            left,
            points: points(),
        },
        Need::ForeignCommit,
        Need::PrClosed(pr_id()),
        Need::ConflictUnclear,
        Need::CheckNeedsYou("deploy".into()),
        Need::Unproven(vec![Gap::ChecksChanged("a.yml".into())]),
        Need::NotCleanWithTeam(points()),
        Need::WaitedTooLong(Why::AiReview),
        Need::NotReadable(vec!["phase".into()]),
        Need::ReviewerLogin("opencode auth login".into()),
        Need::NotReady(ReadyAnswer {
            readiness: Readiness::Unclear("Nobody says who pays.".into()),
            questions: vec!["Who pays?".into()],
        }),
        Need::NotChecked("The answer could not be read".into()),
    ];
    let others = [
        Hold::Paused,
        Hold::TakenOver,
        Hold::AskPush,
        Hold::Weakened(vec![WeakId("w1".into())]),
    ];
    let needs = needs.into_iter().map(Hold::Needs);
    others.into_iter().chain(needs).collect()
}

pub fn run_notes() -> RunNotes {
    RunNotes {
        step: Uuid::from_u128(20),
        words: "I built the form.".into(),
        refused: vec!["git push".into()],
        blocked: vec!["example.com was not allowed".into()],
        left_out: vec!["HTTPS_PROXY".into()],
        about_login: Some("Log in again".into()),
        is_memory_open: true,
    }
}

/// Every field, every phase and every kind of question.
pub fn work_views() -> Vec<WorkView> {
    let first = WorkView {
        id: WorkId(Uuid::from_u128(1)),
        account: Some(account()),
        me: Some("a1".into()),
        story: key(),
        repo: "shop/pay".into(),
        branch: "feat/pay-1".into(),
        agent: Some("claude".into()),
        phase: Phase::Doing(Step::Fix),
        step: Some(Step::Rerun { run: 5, attempt: 1 }),
        hold: None,
        wait: Some(Waiting {
            why: Why::UsageLimit,
            since: at(3),
            until: Some(at(9)),
        }),
        since: at(1),
        round: 2,
        pr: Some(pr_id()),
        spent: spent(),
        place: Some(0),
        trouble: Some("The disk is full.".into()),
        last_run: Some(run_notes()),
        left: Some(left_over()),
    };
    let phases = [
        Phase::Queued,
        Phase::Checking,
        Phase::Clean,
        Phase::WithTeam,
        Phase::Merged,
        Phase::Dropped,
    ];
    let phases = phases.map(|phase| (phase, None));
    let held = holds()
        .into_iter()
        .map(|hold| (Phase::Checking, Some(hold)));
    let rest = phases.into_iter().chain(held).zip(2..);
    let rest = rest.map(|((phase, hold), number)| WorkView {
        id: WorkId(Uuid::from_u128(number)),
        account: None,
        me: None,
        agent: None,
        phase,
        step: None,
        hold,
        wait: None,
        pr: None,
        spent: Spent::default(),
        place: None,
        trouble: None,
        last_run: None,
        left: None,
        ..first.clone()
    });
    let rest: Vec<_> = rest.collect();
    std::iter::once(first).chain(rest).collect()
}

pub fn work_requests() -> Vec<WorkRequest> {
    let work = WorkId(Uuid::from_u128(1));
    let start = |is_known: bool| {
        WorkRequest::Start(HandOver {
            story: StoryKey("PAY-2".into()),
            account: is_known.then(account),
            me: is_known.then(|| "a1".into()),
            repo: "shop/pay".into(),
            agent: is_known.then(|| "claude".into()),
            model: is_known.then(|| "opus".into()),
            branch: "feat/PAY-2".into(),
            reviewer: Reviewer {
                id: "opencode".into(),
                name: "OpenCode".into(),
                model: is_known.then(|| "openai/gpt-5".into()),
            },
        })
    };
    let wishes = [
        UserWish::Pause,
        UserWish::Go,
        UserWish::GoAs("U_lena".into()),
        UserWish::TakeOver,
        UserWish::HandBack,
        UserWish::Accept {
            checks: vec![WeakId("w1".into())],
            reason: "It was a bad test".into(),
        },
        UserWish::Decide {
            point: Open::Finding(FindingId("f1".into())),
            leave: Some("Nobody pays in yen".into()),
        },
        UserWish::Decide {
            point: Open::Remark(RemarkId("r1".into())),
            leave: None,
        },
        UserWish::Undo,
        UserWish::SendBack("Also for Visa".into()),
        UserWish::Drop,
        UserWish::CheckAgain,
    ];
    let wishes = wishes.map(|what| WorkRequest::Tell {
        work,
        seen: at(1),
        what,
    });
    let first = [
        start(true),
        start(false),
        WorkRequest::Move { work, place: 1 },
    ];
    first.into_iter().chain(wishes).collect()
}
