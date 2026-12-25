//! What happens to started stories, open pull requests and older runs.

use super::*;
use crate::domain::checks::tests::check;
use crate::domain::fixtures::*;
use crate::domain::*;

const UPDATED: i64 = 40;

fn verdict(person: Person, verdict: Verdict) -> Review {
    Review {
        verdict,
        ..review(person, 3)
    }
}

/// A pull request of Alex for PAY-1 with these reviewers.
fn linked(number: u32, reviewers: Vec<Review>) -> Pr {
    Pr {
        story: Some(key("PAY-1")),
        updated: at(UPDATED),
        reviewers,
        ..pr(number)
    }
}

fn approved(number: u32) -> Pr {
    Pr {
        merge: MergeState::Ready,
        clean: Cleanliness::Clean(Sha("c01".into())),
        ..linked(number, vec![verdict(lena(), Verdict::Approved)])
    }
}

fn changes_requested(number: u32) -> Pr {
    linked(number, vec![verdict(lena(), Verdict::ChangesRequested)])
}

fn merged(number: u32) -> Pr {
    Pr {
        state: PrState::Merged(at(9)),
        ..approved(number)
    }
}

fn draft(pr: Pr) -> Pr {
    let merge = MergeState::Blocked {
        by: vec![MergeBlock::Draft],
        gaps: Vec::new(),
    };
    Pr {
        draft: true,
        merge,
        ..pr
    }
}

fn storyless(pr: Pr) -> Pr {
    Pr { story: None, ..pr }
}

fn with_prs(prs: Vec<Pr>) -> WorkList {
    work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        prs,
        ..snapshot()
    })
}

fn summary(items: &[WorkItem]) -> Vec<(ItemRef, &str, Timestamp)> {
    items
        .iter()
        .map(|i| (i.item.clone(), i.reason.as_str(), i.since))
        .collect()
}

fn pay_1() -> ItemRef {
    ItemRef::Story(key("PAY-1"))
}

#[test]
fn an_approved_pr_is_ready_to_merge() {
    let list = with_prs(vec![approved(1)]);

    assert_eq!(
        summary(&list.needs_you),
        [(pay_1(), "ready to merge", at(UPDATED))]
    );
    assert!(list.todo.is_empty());
}

/// GitHub's word counts, and a check that nobody requires can still have failed.
#[test]
fn a_pr_is_ready_only_if_nothing_speaks_against_it() {
    let ready = approved(1);
    let with_check = |state| Pr {
        checks: vec![check("build", state)],
        ..ready.clone()
    };
    let one_more = |verdict| Pr {
        reviewers: [
            ready.reviewers.clone(),
            vec![self::verdict(jonas(), verdict)],
        ]
        .concat(),
        ..ready.clone()
    };
    let with_merge = |merge| Pr {
        merge,
        ..ready.clone()
    };
    let doubtful = |gap| Pr {
        clean: Cleanliness::Unknown(vec![gap]),
        ..ready.clone()
    };
    let cases = [
        (with_check(CheckState::Passed), true),
        (with_check(CheckState::Failed), false),
        (with_check(CheckState::Cancelled), false),
        (with_check(CheckState::Skipped), true),
        (with_check(CheckState::Running), false),
        (with_check(CheckState::Stale), false),
        (with_check(CheckState::Other), false),
        (doubtful(Gap::NotReadYet), false),
        (doubtful(Gap::ChecksNotReadable), false),
        (doubtful(Gap::SourceFailed("the rules".into())), false),
        (doubtful(Gap::MoreThanWeRead("checks".into())), false),
        (doubtful(Gap::NoCheckRan), true),
        (one_more(Verdict::Commented), true),
        (one_more(Verdict::Dismissed), true),
        (one_more(Verdict::Waiting), false),
        (linked(1, Vec::new()), false),
        (
            with_merge(MergeState::Unknown(vec![Gap::QueueUnknown])),
            false,
        ),
        (draft(ready.clone()), false),
    ];

    for (pr, is_ready) in cases {
        assert_eq!(is_mergeable(&pr), is_ready, "{pr:?}");
        let list = with_prs(vec![pr.clone()]);
        let reasons = summary(&list.needs_you);
        let is_listed = reasons.contains(&(pay_1(), "ready to merge", at(UPDATED)));
        assert_eq!(is_listed, is_ready, "{pr:?}");
        // The story is still listed somewhere.
        let groups = [list.needs_you, list.waiting, list.todo];
        assert_eq!(groups.concat().len(), 1, "{pr:?}");
    }
}

#[test]
fn ready_to_merge_gives_way_to_any_other_reason() {
    let commented = Pr {
        remarks: Some(vec![remark(jonas(), UPDATED + 1)]),
        ..approved(1)
    };

    let list = with_prs(vec![commented]);

    assert_eq!(
        summary(&list.needs_you),
        [(pay_1(), "Jonas commented", at(UPDATED + 1))]
    );
}

#[test]
fn requested_changes_need_you() {
    let list = with_prs(vec![changes_requested(1)]);

    assert_eq!(
        summary(&list.needs_you),
        [(pay_1(), "Lena wants changes", at(UPDATED))]
    );
}

#[test]
fn a_reason_of_any_pr_counts() {
    let waiting = linked(1, vec![review(jonas(), 3)]);

    let list = with_prs(vec![merged(2), waiting, changes_requested(3)]);

    assert_eq!(
        summary(&list.needs_you),
        [(pay_1(), "Lena wants changes", at(UPDATED))]
    );
    assert!(list.waiting.is_empty());
}

#[test]
fn a_story_with_only_merged_prs_is_not_done_yet() {
    let list = with_prs(vec![merged(1), merged(2)]);

    assert_eq!(
        summary(&list.todo),
        [(pay_1(), "merged, not done yet", Timestamp::MAX)]
    );
}

#[test]
fn a_started_story_that_nothing_else_covers_is_in_progress() {
    let cases = [
        vec![linked(1, Vec::new())],
        vec![draft(approved(1))],
        vec![merged(1), linked(2, Vec::new())],
    ];

    for prs in cases {
        let list = with_prs(prs);

        assert_eq!(
            summary(&list.todo),
            [(pay_1(), "in progress", Timestamp::MAX)]
        );
        assert!(list.needs_you.is_empty());
    }
}

fn todo_of_sprints(active: bool) -> Vec<ItemRef> {
    let sprint = |id, active| Sprint {
        id,
        name: format!("Sprint {id}"),
        goal: String::new(),
        ends: None,
        active,
    };
    let in_sprint = |story: Story, sprint| Story { sprint, ..story };
    let list = work_list(&Snapshot {
        sprints: vec![sprint(1, active), sprint(2, false)],
        stories: vec![
            in_sprint(story("PAY-1"), Some(1)),
            in_sprint(story("PAY-2"), Some(2)),
            in_sprint(story("PAY-3"), None),
            in_sprint(started("PAY-4"), Some(2)),
        ],
        ..snapshot()
    });
    list.todo.into_iter().map(|i| i.item).collect()
}

#[test]
fn todo_holds_unstarted_stories_of_the_active_sprint() {
    let expected = ["PAY-4", "PAY-1"].map(|name| ItemRef::Story(key(name)));

    assert_eq!(todo_of_sprints(true), expected);
}

#[test]
fn todo_holds_all_unstarted_stories_without_an_active_sprint() {
    let expected = ["PAY-4", "PAY-1", "PAY-2", "PAY-3"].map(|name| ItemRef::Story(key(name)));

    assert_eq!(todo_of_sprints(false), expected);
}

#[test]
fn my_pr_without_a_story_follows_the_same_rules() {
    let item = ItemRef::Pr(pr_id(1));
    let cases = [
        (approved(1), "ready to merge", at(UPDATED)),
        (changes_requested(1), "Lena wants changes", at(UPDATED)),
    ];
    for (pr, reason, since) in cases {
        let list = with_prs_only(storyless(pr));

        assert_eq!(summary(&list.needs_you), [(item.clone(), reason, since)]);
        assert!(list.todo.is_empty());
    }

    let waiting = with_prs_only(storyless(linked(1, vec![review(lena(), 3)])));
    let idle = with_prs_only(storyless(linked(1, Vec::new())));

    assert_eq!(
        summary(&waiting.waiting),
        [(item.clone(), "waiting for Lena", at(3))]
    );
    assert!(waiting.todo.is_empty());
    assert_eq!(summary(&idle.todo), [(item, "in progress", Timestamp::MAX)]);
}

fn with_prs_only(pr: Pr) -> WorkList {
    work_list(&Snapshot {
        prs: vec![pr],
        ..snapshot()
    })
}

#[test]
fn a_merged_or_foreign_pr_without_a_story_is_not_listed() {
    let cases = [
        storyless(merged(1)),
        Pr {
            author: jonas(),
            ..storyless(approved(1))
        },
        Pr {
            author: jonas(),
            ..storyless(linked(1, Vec::new()))
        },
    ];

    for pr in cases {
        assert_eq!(with_prs_only(pr), WorkList::default());
    }
}

fn run_at(id: u64, state: RunState, second: i64) -> Run {
    Run {
        at: at(second),
        ..run(id, state)
    }
}

fn reasons_of_runs(runs: Vec<Run>) -> Vec<ItemRef> {
    let list = work_list(&Snapshot { runs, ..snapshot() });
    list.needs_you.into_iter().map(|i| i.item).collect()
}

#[test]
fn a_newer_run_clears_an_older_one() {
    for older in [RunState::Failed, RunState::WaitingForApproval] {
        let runs = vec![run_at(2, RunState::Passed, 9), run_at(1, older, 5)];

        assert_eq!(reasons_of_runs(runs), [], "{older:?}");
    }
}

#[test]
fn only_a_run_of_the_same_repo_workflow_and_branch_clears() {
    let failed = run_at(1, RunState::Failed, 5);
    let newer = run_at(2, RunState::Passed, 9);
    let others = [
        Run {
            repo: "shop/web".into(),
            ..newer.clone()
        },
        Run {
            workflow: "lint".into(),
            series: "2".into(),
            ..newer.clone()
        },
        Run {
            branch: "feat/card".into(),
            ..newer
        },
    ];

    for other in others {
        let runs = vec![failed.clone(), other];

        assert_eq!(reasons_of_runs(runs), [ItemRef::Run(1)]);
    }
}

fn every_pr_state() -> Vec<Vec<Pr>> {
    let waiting = |n| linked(n, vec![review(lena(), 3)]);
    let unreviewed = |n| linked(n, Vec::new());
    let states: [fn(u32) -> Pr; 4] = [approved, changes_requested, merged, |n| draft(approved(n))];
    let mut all = vec![Vec::new()];
    let singles = states.iter().map(|state| state(1)).chain([
        waiting(1),
        unreviewed(1),
        draft(unreviewed(1)),
    ]);
    for first in singles {
        all.push(vec![first.clone()]);
        for second in states.iter().map(|state| state(2)).chain([waiting(2)]) {
            all.push(vec![first.clone(), second]);
        }
    }
    all
}

#[test]
fn a_started_story_of_mine_is_in_exactly_one_group() {
    let sessions = [
        None,
        Some(SessionState::Working),
        Some(SessionState::Waiting(Why::asks("Which?"))),
        Some(SessionState::Finished),
        Some(SessionState::Failed("no access".into())),
        Some(SessionState::Stalled),
        Some(SessionState::Running { quiet_since: None }),
        Some(SessionState::Ended(How::Stopped)),
        Some(SessionState::Ended(How::EngineLost)),
    ];
    let columns = ["In Progress", "Review", "Done"];

    for state in &sessions {
        for prs in every_pr_state() {
            for column in columns {
                let list = work_list(&Snapshot {
                    columns: samples::columns(&["To Do", "In Progress", "Review", "Done"]),
                    stories: vec![Story {
                        status: samples::status(column),
                        ..story("PAY-1")
                    }],
                    sessions: state
                        .iter()
                        .map(|x| session("PAY-1", x.clone(), 5))
                        .collect(),
                    prs: prs.clone(),
                    ..snapshot()
                });

                if column != "Done" && *state == Some(SessionState::Working) {
                    assert_eq!(list.agents_working.len(), 1, "{column} {prs:?}");
                }
                let groups = [list.needs_you, list.agents_working, list.waiting, list.todo];
                let found: Vec<ItemRef> = groups.into_iter().flatten().map(|i| i.item).collect();
                let expected = if column == "Done" {
                    vec![]
                } else {
                    vec![pay_1()]
                };
                assert_eq!(found, expected, "{state:?} {column} {prs:?}");
            }
        }
    }
}

#[test]
fn conflicts_need_the_author_of_the_pr() {
    let by_merge = Pr {
        merge: MergeState::Blocked {
            by: vec![MergeBlock::Draft, MergeBlock::Conflict],
            gaps: Vec::new(),
        },
        ..linked(1, Vec::new())
    };
    let by_clean = Pr {
        clean: Cleanliness::NotClean {
            flaws: vec![Flaw::Conflict],
            gaps: Vec::new(),
        },
        ..linked(1, Vec::new())
    };
    for pr in [by_merge, by_clean] {
        let list = with_prs(vec![pr.clone()]);
        let reasons = [(pay_1(), "conflicts", at(UPDATED))];
        assert_eq!(summary(&list.needs_you), reasons);

        let of_lena = Pr {
            author: lena(),
            ..pr.clone()
        };
        assert!(with_prs(vec![of_lena]).needs_you.is_empty());

        // The agent resolves them itself.
        let list = work_list(&Snapshot {
            stories: vec![started("PAY-1")],
            prs: vec![pr],
            sessions: vec![session("PAY-1", SessionState::Working, 1)],
            ..snapshot()
        });
        assert!(list.needs_you.is_empty(), "{:?}", list.needs_you);
    }
}
