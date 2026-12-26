//! A work to play with, and events that fit it.

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use crate::domain::checks::tests::check;
use crate::domain::fixtures::{at, key, pr_id};
use crate::domain::work::*;
use crate::domain::{AiRemark, Check, CheckState, Evidence, RemarkId, RemarkKind, Sha};

pub const NOW: i64 = 1_000_000;

pub fn now() -> Timestamp {
    at(NOW)
}

pub fn minutes(minutes: i64) -> Timestamp {
    at(NOW + minutes * 60)
}

pub fn queued() -> Work {
    let id = WorkId(Uuid::from_u128(0x1111_2222_3333_4444_8555_6666_7777_8888));
    let (repo, branch) = ("shop/pay".into(), "feat/pay-1".into());
    Work::new(id, key("PAY-1"), repo, branch, now())
}

pub fn send(work: &Work, event: &Event) -> Next {
    next(work, event, &LoopRules::default(), now())
}

pub fn send_at(work: &Work, event: &Event, time: Timestamp) -> Next {
    next(work, event, &LoopRules::default(), time)
}

pub fn wish(work: &Work, wish: Wish) -> Next {
    send(work, &Event::User(wish))
}

/// The files that were in the folder when somebody knew it last.
pub fn last_files(work: &Work) -> Tree {
    let last = work.files.trees.last();
    last.cloned().unwrap_or(Tree("start".into()))
}

/// The user gives back the folder and has changed nothing.
pub fn hand_back(work: &Work) -> Next {
    wish(work, Wish::HandBack(last_files(work)))
}

/// The same work after somebody has looked at its folder, in which nothing has
/// changed.
pub fn looked(next: Next) -> Next {
    match &next.order {
        Some(Order::Do(record)) if record.step == Step::ReadFolder => {
            send(&next.work, &well(&next.work))
        }
        _ => next,
    }
}

/// The first order that a work gets has the number 1.
pub fn order(number: u64, text: &str) -> Open {
    let (id, text) = (OrderId(number), text.into());
    Open::Wish { id, text }
}

/// It is known to cost nothing.
fn free() -> Spent {
    Spent {
        micro_dollars: Some(0),
        ..Spent::default()
    }
}

pub fn ends(work: &Work, end: StepEnd) -> Event {
    let record = work.step.as_ref().expect("a step is open");
    Event::Ended {
        step: record.id,
        end,
        spent: free(),
    }
}

pub fn finds(work: &Work, found: Found) -> Event {
    let step = work.step.as_ref().expect("a step is open").id;
    let spent = Some(free());
    Event::Found { step, found, spent }
}

/// The files after a fix that says nothing about its points.
pub fn files(tree: Tree) -> Yield {
    let answers = Vec::new();
    Yield::Files { tree, answers }
}

/// Looks every minute from the first one to the last one, each time with this.
pub fn looks_on(work: Work, event: impl Fn(&Work) -> Event, from: i64, to: i64) -> Work {
    (from..=to).fold(work, |work, minute| {
        send_at(&work, &event(&work), minutes(minute)).work
    })
}

/// What the open step gives if all goes well.
pub fn good(work: &Work) -> Yield {
    let step = work.step.as_ref().expect("a step is open").step;
    let nth = work.counts.steps;
    let tree = Tree(format!("tree {nth}"));
    let commit = Sha(format!("commit {nth}"));
    let head = || work.head.clone().expect("a commit");
    match step {
        Step::Folder => Yield::Folder {
            base: Sha("base".into()),
            tree: Tree("start".into()),
        },
        Step::Plan => Yield::Plan("First the form".into()),
        Step::Build | Step::Fix => files(tree),
        Step::Test => Yield::Tested {
            tree: last_files(work),
            passed: true,
        },
        Step::ReadFolder => Yield::Read(last_files(work)),
        Step::Commit => Yield::Commit(Some(commit)),
        Step::Inspect => Yield::Inspected(Vec::new()),
        Step::Push => Yield::Pushed(head()),
        Step::Open => Yield::Opened(pr_id(1)),
        Step::Review => Yield::Reviewed,
        Step::AskCopilot | Step::Describe | Step::Retitle | Step::Rerun { .. } => Yield::Nothing,
        Step::MergeMain => Yield::MergedMain(Merged::Done { commit, tree }),
    }
}

/// Lets the work go on until this step has begun.
pub fn until(work: Work, step: Step) -> Work {
    go_until(work, |work| {
        work.step.as_ref().is_some_and(|record| record.step == step)
    })
}

/// Lets the work go on until GitHub has to say something.
pub fn checking(work: Work) -> Work {
    go_until(work, |work| work.phase == Phase::Checking)
}

fn go_until(work: Work, is_there: impl Fn(&Work) -> bool) -> Work {
    let mut work = work;
    for _ in 0..50 {
        if is_there(&work) {
            return work;
        }
        work = send(&work, &well(&work)).work;
    }
    panic!("it never gets there: {work:?}");
}

/// The next event if all goes well.
pub fn well(work: &Work) -> Event {
    match &work.step {
        Some(record) if record.attempt == 0 => finds(work, Found::NotDone),
        Some(_) => ends(work, StepEnd::Done(good(work))),
        None => Event::Start,
    }
}

/// A clean pull request at the commit that was pushed.
pub fn facts(work: &Work) -> Facts {
    Facts {
        evidence: Evidence {
            head: work.pushed.clone().unwrap_or(Sha("unknown".into())),
            checks: vec![check("build", CheckState::Passed)],
            runs: Some(Vec::new()),
            required: Vec::new(),
            ai_remarks: Vec::new(),
            conflict: Some(false),
            changed_checks: Vec::new(),
            gaps: Vec::new(),
        },
        findings: Some(Vec::new()),
        disputes: Vec::new(),
        unjudged: Vec::new(),
        wants_review: false,
        weakened: Vec::new(),
        errors: Vec::new(),
        title: "Pay by card".into(),
        can_retitle: false,
        since_push: SignedDuration::from_mins(5),
        pr: PrState::Draft,
    }
}

pub fn with_checks(work: &Work, checks: Vec<Check>) -> Facts {
    let mut facts = facts(work);
    facts.evidence.checks.extend(checks);
    facts
}

/// The check `name` failed with this first error.
pub fn failing(work: &Work, name: &str, error: &str) -> Facts {
    Facts {
        errors: vec![FirstError {
            check: name.into(),
            text: error.into(),
        }],
        ..with_checks(work, vec![check(name, CheckState::Failed)])
    }
}

pub fn open_check(name: &str) -> Open {
    Open::Check {
        name: name.into(),
        run: Some(1),
        job: Some(1),
    }
}

pub fn remark(id: &str) -> AiRemark {
    AiRemark {
        id: RemarkId(id.into()),
        kind: RemarkKind::Thread,
        answer: None,
    }
}

pub fn told(work: &Work, facts: Facts) -> Next {
    send(work, &Event::Facts(Box::new(facts)))
}

pub fn need(work: &Work) -> &Need {
    match &work.hold {
        Some(Hold::Needs(need)) => need,
        other => panic!("no question but {other:?} in {:?}", work.phase),
    }
}

/// The step that this orders to do.
pub fn does(next: &Next) -> Step {
    match &next.order {
        Some(Order::Do(record)) => record.step,
        other => panic!("no step to do but {other:?} in {:?}", next.work),
    }
}

pub fn looks(next: &Next) -> Step {
    match &next.order {
        Some(Order::LookUp(record)) => record.step,
        other => panic!("nothing to look up but {other:?} in {:?}", next.work),
    }
}
