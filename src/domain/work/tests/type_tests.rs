//! What is saved and sent keeps its form.

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::domain::fixtures::{at, pr_id};
use crate::domain::work::*;
use crate::domain::{Gap, Readiness, ReadyAnswer, RemarkId, Sha};

fn wish(text: &str) -> Open {
    let (id, text) = (OrderId(1), text.into());
    Open::Wish { id, text }
}

fn assert_kept<T: Serialize + DeserializeOwned + PartialEq + Debug>(all: Vec<T>) {
    for value in all {
        let text = serde_json::to_string(&value).expect("write");
        let read: T = serde_json::from_str(&text).expect("read");
        assert_eq!(read, value, "{text}");
    }
}

#[test]
fn ends_of_steps_are_kept() {
    let sha = || Sha("a1".into());
    let tree = || Tree("t1".into());
    let yields = [
        Yield::Nothing,
        Yield::Folder {
            base: sha(),
            tree: tree(),
        },
        Yield::Read(tree()),
        Yield::Judged(ReadyAnswer {
            readiness: Readiness::TooBig("It is two stories.".into()),
            questions: vec!["Which first?".into()],
        }),
        Yield::NotJudged("no answer".into()),
        Yield::Plan("First the form".into()),
        Yield::Outdated,
        Yield::Files {
            tree: tree(),
            answers: vec![Answer {
                point: Open::Finding(FindingId("f".into())),
                how: Settled::Rejected("It is meant so".into()),
            }],
        },
        Yield::Tested {
            tree: tree(),
            passed: false,
        },
        Yield::Commit(None),
        Yield::Inspected(vec![WeakId("w1".into())]),
        Yield::Pushed(sha()),
        Yield::Opened(pr_id(1)),
        Yield::Reviewed,
        Yield::MergedMain(Merged::Nothing),
        Yield::MergedMain(Merged::Conflict {
            files: vec!["a.rs".into()],
            tree: Tree("in conflict".into()),
        }),
        Yield::MergedMain(Merged::Done {
            commit: sha(),
            tree: tree(),
        }),
    ];
    let others = [
        StepEnd::Failed {
            why: "no space".into(),
            again: true,
        },
        StepEnd::Limit(LimitKind::Turns),
        StepEnd::UsageLimit { until: Some(at(9)) },
        StepEnd::Login("claude login".into()),
        StepEnd::GaveUp("The story contradicts itself".into()),
        StepEnd::Stalled,
        StepEnd::Stopped,
    ];
    assert_kept(
        yields
            .into_iter()
            .map(StepEnd::Done)
            .chain(others)
            .collect(),
    );
}

#[test]
fn questions_are_kept() {
    let open = vec![
        Open::Check {
            name: "build".into(),
            run: Some(1),
            job: None,
        },
        Open::Remark(RemarkId("r".into())),
        Open::Finding(FindingId("f".into())),
        Open::Conflict(Vec::new()),
        wish("Use the old form"),
        Open::Weakened(WeakId("w".into())),
        Open::Undo {
            id: OrderId(2),
            check: WeakId("w".into()),
        },
    ];
    let rerun = Step::Rerun { run: 1, attempt: 2 };
    assert_kept(vec![
        Hold::Paused,
        Hold::TakenOver,
        Hold::AskPush,
        Hold::Weakened(vec![WeakId("w".into())]),
        Hold::Needs(Need::StepFailed {
            step: rerun,
            why: "refused".into(),
        }),
        Hold::Needs(Need::NoProgress {
            sign: Standstill::OldTree,
            open,
        }),
        Hold::Needs(Need::NotReady(ReadyAnswer {
            readiness: Readiness::Unclear("Nobody says who pays.".into()),
            questions: vec!["Who pays?".into()],
        })),
        Hold::Needs(Need::NotChecked("no answer".into())),
        Hold::Needs(Need::MergesUsed),
        Hold::Needs(Need::Disputed(vec![Open::Finding(FindingId("f".into()))])),
        Hold::Needs(Need::NotFinished {
            left: LeftOver {
                orders: vec![wish("Use the old form")],
                done: vec![Open::Undo {
                    id: OrderId(2),
                    check: WeakId("w".into()),
                }],
                commit: Some(Sha("a1".into())),
                change: Change::Theirs,
                is_incomplete: false,
            },
            points: vec![Open::Remark(RemarkId("r".into()))],
        }),
        Hold::Needs(Need::Unproven(vec![Gap::NoCheckRan])),
        Hold::Needs(Need::WaitedTooLong(Why::Unreachable)),
    ]);
}

#[test]
fn an_unknown_part_of_what_was_spent_does_not_hide_the_known_one() {
    let known = Spent {
        is_price_complete: false,
        seconds: 5,
        turns: Some(2),
        tokens: None,
        micro_dollars: Some(u64::MAX),
    };
    let unknown = Spent {
        seconds: 1,
        ..Spent::default()
    };

    assert_eq!(known.plus(unknown).turns, Some(2));
    assert_eq!(unknown.plus(known).seconds, 6);
    assert_eq!(known.plus(known).micro_dollars, Some(u64::MAX));
    assert_eq!(known.plus(known).tokens, None);
    assert!(!unknown.plus(known).is_price_complete);
    assert!(unknown.plus(unknown).is_price_complete);
}

#[test]
fn steps_and_waits_are_kept() {
    let conversation = Conversation {
        id: Uuid::from_u128(1),
        is_started: true,
    };
    let record = StepRecord {
        id: Uuid::from_u128(2),
        step: Step::Rerun { run: 7, attempt: 1 },
        attempt: 0,
        before: Before {
            conversation: Some(conversation),
            ..Before::default()
        },
        began: at(1),
        is_left: true,
        is_stopped: false,
        is_counted: true,
        is_gone: false,
        why: None,
    };
    assert_kept(vec![record]);
    assert_kept(vec![Waited {
        why: Why::ChecksRunning,
        seconds: 60,
        looked: at(60),
    }]);

    assert_kept(vec![PrState::Draft, PrState::Ready, PrState::Closed]);
}
