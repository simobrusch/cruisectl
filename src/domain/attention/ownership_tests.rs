//! Whose pull requests, stories, sessions and runs count.

use super::*;
use crate::domain::fixtures::*;
use crate::domain::*;

fn judged(verdict: Verdict) -> Pr {
    Pr {
        story: Some(key("PAY-1")),
        reviewers: vec![Review {
            verdict,
            ..review(lena(), 3)
        }],
        merge: MergeState::Ready,
        clean: Cleanliness::Clean(Sha("c01".into())),
        ..pr(1)
    }
}

fn by_jonas(pr: Pr) -> Pr {
    Pr {
        author: jonas(),
        ..pr
    }
}

fn summary(items: &[WorkItem]) -> Vec<(ItemRef, &str)> {
    items
        .iter()
        .map(|i| (i.item.clone(), i.reason.as_str()))
        .collect()
}

fn story_ref(name: &str) -> ItemRef {
    ItemRef::Story(key(name))
}

fn pr_ref(number: u32) -> ItemRef {
    ItemRef::Pr(pr_id(number))
}

fn with(stories: Vec<Story>, prs: Vec<Pr>, sessions: Vec<Session>) -> WorkList {
    work_list(&Snapshot {
        stories,
        prs,
        sessions,
        ..snapshot()
    })
}

#[test]
fn a_colleagues_pr_on_my_story_is_not_mine_to_follow() {
    for verdict in [
        Verdict::Approved,
        Verdict::ChangesRequested,
        Verdict::Waiting,
    ] {
        let list = with(
            vec![started("PAY-1")],
            vec![by_jonas(judged(verdict))],
            Vec::new(),
        );

        assert_eq!(summary(&list.todo), [(story_ref("PAY-1"), "in progress")]);
        assert!(list.needs_you.is_empty(), "{verdict:?}");
        assert!(list.waiting.is_empty(), "{verdict:?}");
    }
}

#[test]
fn a_merged_pr_of_a_colleague_counts_for_my_story() {
    let merged = Pr {
        state: PrState::Merged(at(9)),
        ..by_jonas(judged(Verdict::Approved))
    };

    let list = with(vec![started("PAY-1")], vec![merged], Vec::new());

    assert_eq!(
        summary(&list.todo),
        [(story_ref("PAY-1"), "merged, not done yet")]
    );
}

#[test]
fn a_review_on_a_done_story_that_is_not_mine_still_shows() {
    let asked = by_jonas(Pr {
        reviewers: vec![review(alex(), 3)],
        ..judged(Verdict::Waiting)
    });

    for assignee in [Some(lena()), None] {
        let done = Story {
            status: samples::status("Done"),
            assignee,
            ..story("PAY-1")
        };

        let list = with(vec![done], vec![asked.clone()], Vec::new());

        assert_eq!(
            summary(&list.needs_you),
            [(story_ref("PAY-1"), "your review")]
        );
    }
}

#[test]
fn ready_to_merge_beats_unclear() {
    let unclear = Story {
        readiness: Readiness::Unclear("no criteria".into()),
        ..story("PAY-1")
    };

    let list = with(vec![unclear], vec![judged(Verdict::Approved)], Vec::new());

    assert_eq!(
        summary(&list.needs_you),
        [(story_ref("PAY-1"), "ready to merge")]
    );
}

#[test]
fn only_the_newest_session_of_a_story_counts() {
    let old = [SessionState::Failed("x".into()), SessionState::Finished];

    for state in old {
        let sessions = vec![
            session("PAY-1", SessionState::Working, 9),
            session("PAY-1", state, 5),
        ];

        let list = with(vec![started("PAY-1")], Vec::new(), sessions);

        assert_eq!(list.needs_you, []);
        assert_eq!(
            summary(&list.agents_working),
            [(story_ref("PAY-1"), "claude works")]
        );
    }
}

#[test]
fn an_older_working_session_does_not_hold_back_changes() {
    let sessions = vec![
        session("PAY-1", SessionState::Working, 5),
        session("PAY-1", SessionState::Finished, 9),
    ];

    let list = with(
        vec![started("PAY-1")],
        vec![judged(Verdict::ChangesRequested)],
        sessions,
    );

    assert!(list.agents_working.is_empty());
    assert_eq!(list.needs_you[0].since, at(1));
    assert_eq!(list.needs_you[0].reason, "Lena wants changes");
}

#[test]
fn a_session_and_a_pr_of_an_unknown_story_are_one_item() {
    let working = vec![session("PAY-1", SessionState::Working, 5)];

    let list = with(Vec::new(), vec![judged(Verdict::Waiting)], working);

    assert_eq!(summary(&list.agents_working), [(pr_ref(1), "claude works")]);
    assert!(list.waiting.is_empty());
    assert!(list.todo.is_empty());
}

#[test]
fn a_session_of_an_unknown_story_without_a_pr_is_listed_by_its_key() {
    let asking = vec![session("PAY-1", SessionState::Stalled, 5)];

    let list = with(Vec::new(), Vec::new(), asking);

    assert_eq!(
        summary(&list.needs_you),
        [(story_ref("PAY-1"), "agent stalled")]
    );
}

#[test]
fn without_columns_every_story_is_unstarted() {
    let unclear = Story {
        readiness: Readiness::Unclear("no criteria".into()),
        ..story("PAY-1")
    };
    let ready = Story {
        readiness: Readiness::Ready,
        ..started("PAY-2")
    };

    let list = work_list(&Snapshot {
        columns: Vec::new(),
        stories: vec![unclear, ready],
        ..snapshot()
    });

    assert_eq!(summary(&list.needs_you), [(story_ref("PAY-1"), "unclear")]);
    assert_eq!(summary(&list.todo), [(story_ref("PAY-2"), "ready")]);
}

fn agent_on_lenas_story(pr: Pr) -> WorkList {
    let theirs = Story {
        assignee: Some(lena()),
        ..started("PAY-1")
    };
    let working = vec![session("PAY-1", SessionState::Working, 5)];
    with(vec![theirs], vec![pr], working)
}

#[test]
fn an_agent_on_a_colleagues_story_covers_my_judged_pr() {
    for verdict in [Verdict::Approved, Verdict::ChangesRequested] {
        let list = agent_on_lenas_story(judged(verdict));

        assert_eq!(list.agents_working.len(), 1);
        assert_eq!(list.todo, [], "{verdict:?}");
        assert_eq!(list.needs_you, [], "{verdict:?}");
    }
}

/// Nobody of the team has looked at it yet.
#[test]
fn an_approval_by_copilot_is_no_colleague() {
    let mut pr = judged(Verdict::Approved);
    pr.reviewers.push(Review {
        ai: Some(AiReview {
            effort: None,
            first_line: String::new(),
        }),
        ..pr.reviewers[0].clone()
    });
    assert_eq!(
        agent_on_lenas_story(pr.clone()).todo,
        [],
        "Lena approved too"
    );

    pr.reviewers.remove(0);
    let list = agent_on_lenas_story(pr);
    assert_eq!(summary(&list.todo), [(pr_ref(1), "in progress")]);
}

#[test]
fn a_comment_or_review_still_shows_next_to_that_agent() {
    let commented = Pr {
        remarks: Some(vec![remark(lena(), 7)]),
        ..judged(Verdict::Approved)
    };
    let to_review = by_jonas(Pr {
        reviewers: vec![review(alex(), 3)],
        ..judged(Verdict::Waiting)
    });
    let cases = [(commented, "Lena commented"), (to_review, "your review")];

    for (pr, reason) in cases {
        let list = agent_on_lenas_story(pr);

        assert_eq!(list.needs_you.len(), 1);
        assert_eq!(list.needs_you[0].reason, reason);
    }
}

fn run_at(id: u64, state: RunState, second: i64) -> Run {
    Run {
        at: at(second),
        ..run(id, state)
    }
}

fn after_an_older(older: RunState, newer: RunState) -> Vec<ItemRef> {
    let list = work_list(&Snapshot {
        runs: vec![run_at(1, older, 5), run_at(2, newer, 9)],
        ..snapshot()
    });
    list.needs_you.into_iter().map(|i| i.item).collect()
}

#[test]
fn only_a_newer_pass_clears_a_failure() {
    let keeping = [
        RunState::Cancelled,
        RunState::Queued,
        RunState::Running,
        RunState::WaitingForApproval,
    ];

    for newer in keeping {
        let items = after_an_older(RunState::Failed, newer);

        assert!(items.contains(&ItemRef::Run(1)), "{newer:?}");
    }
    assert_eq!(after_an_older(RunState::Failed, RunState::Passed), []);
}

#[test]
fn a_newer_failure_replaces_an_older_one() {
    let items = after_an_older(RunState::Failed, RunState::Failed);

    assert_eq!(items, [ItemRef::Run(2)]);
}

#[test]
fn any_newer_run_clears_a_wait_for_approval() {
    let newer_states = [
        RunState::Cancelled,
        RunState::Queued,
        RunState::Running,
        RunState::Passed,
    ];

    for newer in newer_states {
        let items = after_an_older(RunState::WaitingForApproval, newer);

        assert_eq!(items, [], "{newer:?}");
    }
}

#[test]
fn waiting_and_agents_working_are_oldest_first() {
    let waiting_pr = |number, name: &str, asked| Pr {
        story: Some(key(name)),
        reviewers: vec![review(lena(), asked)],
        ..pr(number)
    };
    let stories = ["PAY-1", "PAY-2", "PAY-3", "PAY-4", "PAY-5", "PAY-6"];

    let list = with(
        stories.map(started).into(),
        vec![
            waiting_pr(1, "PAY-1", 30),
            waiting_pr(2, "PAY-2", 10),
            waiting_pr(3, "PAY-3", 20),
        ],
        vec![
            session("PAY-4", SessionState::Working, 30),
            session("PAY-5", SessionState::Working, 10),
            session("PAY-6", SessionState::Working, 20),
        ],
    );

    let items = |group: Vec<WorkItem>| group.into_iter().map(|i| i.item).collect::<Vec<_>>();
    assert_eq!(
        items(list.waiting),
        ["PAY-2", "PAY-3", "PAY-1"].map(story_ref)
    );
    assert_eq!(
        items(list.agents_working),
        ["PAY-5", "PAY-6", "PAY-4"].map(story_ref)
    );
}

#[test]
fn a_session_of_an_unknown_story_prefers_my_pr_then_an_unmerged_one() {
    let of = |number, author, is_merged, updated| Pr {
        story: Some(key("PAY-1")),
        author,
        state: if is_merged {
            PrState::Merged(at(9))
        } else {
            PrState::Open
        },
        updated: at(updated),
        ..pr(number)
    };
    let cases = [
        // Mine beats a newer one of a colleague, even when merged.
        vec![of(1, alex(), true, 1), of(2, jonas(), false, 9)],
        // Unmerged beats newer.
        vec![of(1, alex(), false, 1), of(2, alex(), true, 9)],
        // Then the newest wins.
        vec![of(1, alex(), false, 9), of(2, alex(), false, 1)],
    ];

    for prs in cases {
        let working = vec![session("PAY-1", SessionState::Working, 5)];

        let list = with(Vec::new(), prs.clone(), working);

        assert_eq!(
            summary(&list.agents_working),
            [(pr_ref(1), "claude works")],
            "{prs:?}"
        );
    }
}

#[test]
fn of_two_sessions_with_the_same_time_the_later_one_counts() {
    let asking = SessionState::Waiting(Why::asks("Which?"));
    let cases = [
        (asking.clone(), SessionState::Finished, "your check"),
        (SessionState::Finished, asking, "agent asks"),
    ];

    for (first, later, reason) in cases {
        let sessions = vec![session("PAY-1", first, 5), session("PAY-1", later, 5)];

        let list = with(vec![started("PAY-1")], Vec::new(), sessions);

        assert_eq!(summary(&list.needs_you), [(story_ref("PAY-1"), reason)]);
    }
}
