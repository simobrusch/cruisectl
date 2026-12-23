//! Who has to act next, and which stories and pull requests are mine to act on.

use super::*;
use crate::domain::fixtures::*;
use crate::domain::*;

fn linked(reviewers: Vec<Review>) -> Pr {
    Pr {
        story: Some(key("PAY-1")),
        reviewers,
        ..pr(1)
    }
}

fn judged(verdict: Verdict) -> Pr {
    let review = Review {
        verdict,
        ..review(lena(), 3)
    };
    Pr {
        merge: MergeState::Ready,
        clean: Cleanliness::Clean(Sha("c01".into())),
        ..linked(vec![review])
    }
}

fn summary(items: &[WorkItem]) -> Vec<(ItemRef, &str)> {
    items
        .iter()
        .map(|i| (i.item.clone(), i.reason.as_str()))
        .collect()
}

fn story_ref() -> ItemRef {
    ItemRef::Story(key("PAY-1"))
}

fn with_working_agent(pr: Pr) -> WorkList {
    work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs: vec![pr],
        sessions: vec![session("PAY-1", SessionState::Working, 5)],
        ..snapshot()
    })
}

#[test]
fn a_working_agent_takes_over_requested_changes_and_merging() {
    for verdict in [Verdict::ChangesRequested, Verdict::Approved] {
        let list = with_working_agent(judged(verdict));

        assert_eq!(list.needs_you, [], "{verdict:?}");
        assert_eq!(
            summary(&list.agents_working),
            [(story_ref(), "claude works")]
        );
    }
}

#[test]
fn comments_and_reviews_need_you_while_an_agent_works() {
    let commented = Pr {
        remarks: Some(vec![remark(lena(), 7)]),
        ..linked(Vec::new())
    };
    let to_review = Pr {
        author: lena(),
        ..linked(vec![review(alex(), 3)])
    };
    let cases = [(commented, "Lena commented"), (to_review, "your review")];

    for (pr, reason) in cases {
        let list = with_working_agent(pr);

        assert_eq!(summary(&list.needs_you), [(story_ref(), reason)]);
        assert!(list.agents_working.is_empty());
    }
}

fn unclear_in_sprint(active: bool) -> Vec<ItemRef> {
    let sprint = |id, active| Sprint {
        id,
        name: format!("Sprint {id}"),
        goal: String::new(),
        ends: None,
        active,
    };
    let unclear = |name: &str, rank, sprint| Story {
        rank,
        sprint,
        readiness: Readiness::Unclear("no criteria".into()),
        ..story(name)
    };
    let list = work_list(&Snapshot {
        sprints: vec![sprint(1, active), sprint(2, false)],
        stories: vec![
            unclear("PAY-1", 1, Some(1)),
            unclear("PAY-2", 2, Some(2)),
            unclear("PAY-3", 3, None),
        ],
        ..snapshot()
    });
    assert!(list.todo.is_empty());
    list.needs_you.into_iter().map(|i| i.item).collect()
}

#[test]
fn unclear_follows_the_sprint_rule_of_todo() {
    let all = ["PAY-1", "PAY-2", "PAY-3"].map(|name| ItemRef::Story(key(name)));

    assert_eq!(unclear_in_sprint(true), [story_ref()]);
    assert_eq!(unclear_in_sprint(false), all);
}

/// My pull request on a story of Lena.
fn on_colleagues_story(pr: Pr, column: &str) -> WorkList {
    let theirs = Story {
        assignee: Some(lena()),
        status: samples::status(column),
        ..story("PAY-1")
    };
    work_list(&Snapshot {
        stories: vec![theirs],
        prs: vec![pr],
        ..snapshot()
    })
}

#[test]
fn my_pr_on_a_colleagues_story_appears_as_itself() {
    let commented = Pr {
        remarks: Some(vec![remark(jonas(), 7)]),
        ..linked(Vec::new())
    };
    let needs = [
        (commented, "Jonas commented"),
        (judged(Verdict::Approved), "ready to merge"),
        (judged(Verdict::ChangesRequested), "Lena wants changes"),
    ];
    let item = ItemRef::Pr(pr_id(1));

    for (pr, reason) in needs {
        let list = on_colleagues_story(pr, "In Progress");

        assert_eq!(summary(&list.needs_you), [(item.clone(), reason)]);
        assert!(list.todo.is_empty());
    }

    let waiting = on_colleagues_story(judged(Verdict::Waiting), "In Progress");
    let idle = on_colleagues_story(linked(Vec::new()), "Done");

    assert_eq!(
        summary(&waiting.waiting),
        [(item.clone(), "waiting for Lena")]
    );
    assert_eq!(summary(&idle.todo), [(item, "in progress")]);
}

#[test]
fn my_merged_pr_on_a_colleagues_story_is_not_listed() {
    let merged = Pr {
        state: PrState::Merged(at(9)),
        ..judged(Verdict::Approved)
    };

    assert_eq!(
        on_colleagues_story(merged, "In Progress"),
        WorkList::default()
    );
}
