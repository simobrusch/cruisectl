//! Order and placement of the items.

use super::*;
use crate::domain::fixtures::*;
use crate::domain::*;

fn summary(items: &[WorkItem]) -> Vec<(ItemRef, &str)> {
    items
        .iter()
        .map(|i| (i.item.clone(), i.reason.as_str()))
        .collect()
}

fn story_ref(name: &str) -> ItemRef {
    ItemRef::Story(key(name))
}

fn linked(number: u32, story: &str) -> Pr {
    Pr {
        story: Some(key(story)),
        ..pr(number)
    }
}

fn unclear(name: &str, rank: u32) -> Story {
    Story {
        rank,
        readiness: Readiness::Unclear("no criteria".into()),
        ..story(name)
    }
}

#[test]
fn needs_you_is_oldest_first_with_unclear_stories_last_by_rank() {
    let list = work_list(&Snapshot {
        stories: vec![
            unclear("PAY-3", 3),
            unclear("PAY-2", 2),
            started("PAY-4"),
            started("PAY-5"),
        ],
        sessions: vec![
            session("PAY-4", SessionState::Finished, 20),
            session("PAY-5", SessionState::Finished, 10),
        ],
        ..snapshot()
    });

    let keys: Vec<_> = list.needs_you.into_iter().map(|i| i.item).collect();
    let expected = ["PAY-5", "PAY-4", "PAY-2", "PAY-3"].map(story_ref);
    assert_eq!(keys, expected);
}

#[test]
fn an_item_with_several_reasons_appears_once_with_the_oldest() {
    let mine = Pr {
        remarks: Some(vec![remark(lena(), 30), remark(jonas(), 8)]),
        ..linked(1, "PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs: vec![mine],
        sessions: vec![session("PAY-1", SessionState::Finished, 20)],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.needs_you),
        [(story_ref("PAY-1"), "Jonas commented")]
    );
    assert_eq!(list.needs_you[0].since, at(8));
}

#[test]
fn needs_you_wins_over_agents_working_and_waiting() {
    let mine = Pr {
        reviewers: vec![review(lena(), 3)],
        ..linked(1, "PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs: vec![mine],
        sessions: vec![
            session("PAY-1", SessionState::Working, 2),
            session("PAY-1", SessionState::Stalled, 9),
        ],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.needs_you),
        [(story_ref("PAY-1"), "agent stalled")]
    );
    assert!(list.agents_working.is_empty());
    assert!(list.waiting.is_empty());
    assert!(list.todo.is_empty());
}

#[test]
fn agents_working_wins_over_waiting() {
    let mine = Pr {
        reviewers: vec![review(lena(), 3)],
        ..linked(1, "PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs: vec![mine],
        sessions: vec![session("PAY-1", SessionState::Working, 2)],
        ..snapshot()
    });

    assert_eq!(list.agents_working.len(), 1);
    assert!(list.waiting.is_empty());
}

#[test]
fn my_story_waits_for_the_reviewer_asked_first() {
    let first = Pr {
        reviewers: vec![review(jonas(), 6), review(lena(), 3)],
        ..linked(1, "PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs: vec![first],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.waiting),
        [(story_ref("PAY-1"), "waiting for Lena")]
    );
    assert_eq!(list.waiting[0].since, at(3));
    assert!(list.todo.is_empty());
}

#[test]
fn todo_lists_started_stories_first_and_then_by_rank() {
    let ranked = |name: &str, rank: u32, readiness: Readiness| Story {
        rank,
        readiness,
        ..story(name)
    };
    let begun = Story {
        rank: 9,
        ..started("PAY-9")
    };

    let list = work_list(&Snapshot {
        stories: vec![
            ranked("PAY-3", 3, Readiness::Unknown),
            ranked("PAY-2", 2, Readiness::TooBig("split it".into())),
            ranked("PAY-1", 1, Readiness::Ready),
            begun,
        ],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.todo),
        [
            (story_ref("PAY-9"), "in progress"),
            (story_ref("PAY-1"), "ready"),
            (story_ref("PAY-2"), "too big"),
            (story_ref("PAY-3"), ""),
        ]
    );
}

#[test]
fn done_stories_appear_nowhere() {
    let done = Story {
        status: samples::status("Done"),
        ..story("PAY-1")
    };
    let mine = Pr {
        remarks: Some(vec![remark(lena(), 4)]),
        reviewers: vec![review(lena(), 3)],
        ..linked(1, "PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![done],
        prs: vec![mine],
        sessions: vec![session("PAY-1", SessionState::Finished, 2)],
        ..snapshot()
    });

    assert_eq!(list, WorkList::default());
}

#[test]
fn a_pr_of_a_story_appears_as_that_story() {
    let theirs = Pr {
        author: lena(),
        reviewers: vec![review(alex(), 3)],
        ..linked(1, "PAY-1")
    };
    let colleagues = Story {
        assignee: Some(lena()),
        ..started("PAY-1")
    };

    let list = work_list(&Snapshot {
        stories: vec![colleagues],
        prs: vec![theirs],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.needs_you),
        [(story_ref("PAY-1"), "your review")]
    );
}

#[test]
fn a_pr_of_an_unknown_story_appears_as_itself() {
    let theirs = Pr {
        author: lena(),
        reviewers: vec![review(alex(), 3)],
        ..linked(1, "OPS-7")
    };

    let list = work_list(&Snapshot {
        prs: vec![theirs],
        ..snapshot()
    });

    assert_eq!(
        summary(&list.needs_you),
        [(ItemRef::Pr(pr_id(1)), "your review")]
    );
}
