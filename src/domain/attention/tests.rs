//! One test per rule, each with a snapshot of one item.

use super::*;
use crate::domain::checks::tests::check;
use crate::domain::fixtures::*;
use crate::domain::*;

fn story_item(name: &str, reason: &str, since: i64) -> WorkItem {
    work_item(ItemRef::Story(key(name)), reason, at(since))
}

fn with_session(state: SessionState) -> WorkList {
    work_list(&Snapshot {
        stories: vec![started("PAY-1")],
        sessions: vec![session("PAY-1", state, 5)],
        ..snapshot()
    })
}

fn with_pr(pr: Pr) -> WorkList {
    work_list(&Snapshot {
        prs: vec![pr],
        ..snapshot()
    })
}

fn with_run(run: Run) -> WorkList {
    work_list(&Snapshot {
        runs: vec![run],
        ..snapshot()
    })
}

fn with_story(story: Story) -> WorkList {
    work_list(&Snapshot {
        stories: vec![story],
        ..snapshot()
    })
}

fn waiting(wants: Wants) -> SessionState {
    SessionState::Waiting(Why {
        wants,
        text: String::new(),
    })
}

#[test]
fn a_session_that_stopped_needs_you() {
    let cases = [
        (SessionState::Waiting(Why::asks("Which API?")), "agent asks"),
        (SessionState::Failed("no access".into()), "agent failed"),
        (SessionState::Stalled, "agent stalled"),
        (SessionState::Finished, "your check"),
        (waiting(Wants::Permission), "agent asks"),
        (waiting(Wants::Turn), "your turn"),
        (SessionState::Ended(How::EngineStopped), "agent ended"),
        (SessionState::Ended(How::EngineLost), "agent ended"),
    ];

    for (state, reason) in cases {
        let list = with_session(state);

        assert_eq!(list.needs_you, [story_item("PAY-1", reason, 5)]);
        assert!(list.todo.is_empty());
    }
}

#[test]
fn a_working_session_is_listed_with_the_agents() {
    let list = with_session(SessionState::Working);

    assert!(list.needs_you.is_empty());
    assert_eq!(
        list.agents_working,
        [story_item("PAY-1", "claude works", 5)]
    );
    assert!(list.todo.is_empty());
}

#[test]
fn an_agent_that_tells_nothing_runs() {
    for quiet_since in [None, Some(at(7))] {
        let list = with_session(SessionState::Running { quiet_since });

        let expected = story_item("PAY-1", "claude runs", 5);
        assert_eq!(list.agents_working, [expected]);
        assert!(list.needs_you.is_empty() && list.todo.is_empty());
    }
}

#[test]
fn a_session_that_i_stopped_leaves_the_story_to_me() {
    let list = with_session(SessionState::Ended(How::Stopped));

    assert!(list.needs_you.is_empty() && list.agents_working.is_empty());
    assert_eq!(list.todo.len(), 1);
}

#[test]
fn an_open_comment_on_my_pr_needs_you() {
    let list = with_pr(Pr {
        remarks: Some(vec![remark(lena(), 7)]),
        ..pr(1)
    });

    let expected = work_item(ItemRef::Pr(pr_id(1)), "Lena commented", at(7));
    assert_eq!(list.needs_you, [expected]);
}

#[test]
fn some_comments_do_not_need_you() {
    let ai = RemarkHead {
        from_ai: true,
        ..remark(lena(), 7)
    };
    let answered = RemarkHead {
        open: false,
        ..remark(lena(), 7)
    };
    let cases = [
        Pr {
            remarks: Some(vec![ai]),
            ..pr(1)
        },
        Pr {
            remarks: Some(vec![answered]),
            ..pr(1)
        },
        Pr {
            remarks: Some(vec![remark(alex(), 7)]),
            ..pr(1)
        },
        Pr {
            author: jonas(),
            remarks: Some(vec![remark(lena(), 7)]),
            ..pr(1)
        },
        Pr {
            state: PrState::Merged(at(9)),
            remarks: Some(vec![remark(lena(), 7)]),
            ..pr(1)
        },
    ];

    for case in cases {
        assert_eq!(with_pr(case).needs_you, []);
    }
}

#[test]
fn my_open_review_needs_you() {
    let list = with_pr(Pr {
        author: lena(),
        reviewers: vec![review(alex(), 9)],
        ..pr(2)
    });

    let expected = work_item(ItemRef::Pr(pr_id(2)), "your review", at(9));
    assert_eq!(list.needs_you, [expected]);
}

#[test]
fn a_given_or_merged_review_does_not_need_you() {
    let approved = Review {
        verdict: Verdict::Approved,
        ..review(alex(), 9)
    };
    let cases = [
        Pr {
            author: lena(),
            reviewers: vec![approved],
            ..pr(2)
        },
        Pr {
            author: lena(),
            state: PrState::Merged(at(9)),
            reviewers: vec![review(alex(), 9)],
            ..pr(2)
        },
    ];

    for case in cases {
        assert_eq!(with_pr(case).needs_you, []);
    }
}

/// Jira and GitHub have IDs of their own for the same person.
#[test]
fn my_github_name_is_me_too() {
    let me = Person {
        id: "MDQ6VXNlcjE=".into(),
        name: "alex-on-github".into(),
    };
    let mine = Pr {
        author: me.clone(),
        remarks: Some(vec![remark(me.clone(), 4), remark(lena(), 7)]),
        ..pr(1)
    };
    let to_review = Pr {
        author: lena(),
        reviewers: vec![review(me.clone(), 9)],
        ..pr(2)
    };
    let list = |github_me| {
        work_list(&Snapshot {
            github_me,
            prs: vec![mine.clone(), to_review.clone()],
            ..snapshot()
        })
    };

    let expected = [
        work_item(ItemRef::Pr(pr_id(1)), "Lena commented", at(7)),
        work_item(ItemRef::Pr(pr_id(2)), "your review", at(9)),
    ];
    assert_eq!(list(Some(me)).needs_you, expected);
    assert_eq!(list(None), WorkList::default());
}

#[test]
fn a_run_waiting_for_approval_needs_you() {
    let list = with_run(run(4, RunState::WaitingForApproval));

    let expected = work_item(ItemRef::Run(4), "deployment waits", at(1));
    assert_eq!(list.needs_you, [expected]);
}

/// Its run isn't among the known ones, so only the pull request can be named.
#[test]
fn a_check_waiting_for_approval_needs_you() {
    let waiting = |run, second| Check {
        run: Some(run),
        at: Some(at(second)),
        ..check("deploy", CheckState::AwaitingApproval)
    };
    let with = |state, runs: Vec<Run>| {
        let pr = Pr {
            state,
            // One reason is enough for both, as old as the first.
            checks: vec![waiting(7, 3), waiting(8, 1)],
            ..pr(1)
        };
        let prs = vec![pr];
        let s = Snapshot {
            prs,
            runs,
            ..snapshot()
        };
        work_list(&s).needs_you
    };

    let expected = work_item(ItemRef::Pr(pr_id(1)), "deployment waits", at(1));
    assert_eq!(with(PrState::Open, Vec::new()), [expected]);
    assert_eq!(with(PrState::Closed(at(9)), Vec::new()), []);
    let known = [7, 8].map(|id| Run {
        pr: Some(pr_id(1)),
        series: id.to_string(),
        ..run(id, RunState::WaitingForApproval)
    });
    let runs = [7, 8].map(ItemRef::Run);
    let items = with(PrState::Open, known.to_vec()).into_iter();
    assert_eq!(items.map(|work| work.item).collect::<Vec<_>>(), runs);
}

/// GitHub still waits, whatever else has run on the commit since.
#[test]
fn a_deployment_waits_on_beside_a_run_for_another_event() {
    let reasons = |event: &str| {
        let newer = Run {
            event: event.into(),
            at: at(2),
            ..run(5, RunState::Passed)
        };
        let runs = vec![run(4, RunState::WaitingForApproval), newer];
        let list = work_list(&Snapshot { runs, ..snapshot() });
        let reasons = list.needs_you.into_iter().map(|item| item.reason);
        reasons.collect::<Vec<_>>()
    };

    assert_eq!(reasons("workflow_dispatch"), ["deployment waits"]);
    assert!(reasons("push").is_empty());
}

#[test]
fn a_failed_run_on_main_needs_you() {
    let list = with_run(run(4, RunState::Failed));

    let expected = work_item(ItemRef::Run(4), "deploy failed on main", at(1));
    assert_eq!(list.needs_you, [expected]);
}

#[test]
fn the_default_branch_need_not_be_main() {
    let reasons = |default_branch: Option<&str>, branch: &str| {
        let list = work_list(&Snapshot {
            repos: vec![Repo {
                id: "shop/pay".into(),
                default_branch: default_branch.map(String::from),
                right: RepoRight::Read,
                synced_at: None,
                knows_prs: false,
                quick_environments: Vec::new(),
            }],
            runs: vec![Run {
                branch: branch.into(),
                ..run(4, RunState::Failed)
            }],
            ..snapshot()
        });
        let reasons = list.needs_you.into_iter().map(|item| item.reason);
        reasons.collect::<Vec<_>>()
    };

    assert_eq!(reasons(Some("trunk"), "trunk"), ["deploy failed on trunk"]);
    assert!(reasons(Some("trunk"), "main").is_empty());
    // As long as nobody knows it, the usual names count.
    assert_eq!(reasons(None, "master"), ["deploy failed on master"]);
    assert_eq!(reasons(None, "main"), ["deploy failed on main"]);
    assert!(reasons(None, "trunk").is_empty());
    // The one of a fork is another branch.
    assert!(reasons(Some("main"), "octocat:main").is_empty());
}

#[test]
fn a_failed_run_on_another_branch_does_not_need_you() {
    let list = with_run(Run {
        branch: "feat/card".into(),
        ..run(4, RunState::Failed)
    });

    assert_eq!(list.needs_you, []);
}

#[test]
fn a_failed_run_on_a_branch_of_a_working_agent_does_not_need_you() {
    let linked = Pr {
        story: Some(key("PAY-1")),
        branch: "main".into(),
        ..pr(1)
    };
    let by_branch = run(4, RunState::Failed);
    let by_pr = Run {
        pr: Some(pr_id(1)),
        repo: "shop/web".into(),
        ..run(5, RunState::Failed)
    };

    for failed in [by_branch, by_pr] {
        let list = work_list(&Snapshot {
            stories: vec![started("PAY-1")],
            prs: vec![linked.clone()],
            runs: vec![failed],
            sessions: vec![session("PAY-1", SessionState::Working, 5)],
            ..snapshot()
        });

        assert_eq!(list.needs_you, []);
    }
}

#[test]
fn my_unclear_unstarted_story_needs_you() {
    let list = with_story(Story {
        readiness: Readiness::Unclear("no criteria".into()),
        ..story("PAY-1")
    });

    let expected = work_item(ItemRef::Story(key("PAY-1")), "unclear", Timestamp::MAX);
    assert_eq!(list.needs_you, [expected]);
    assert!(list.todo.is_empty());
}

#[test]
fn a_colleagues_story_is_not_listed() {
    let list = with_story(Story {
        assignee: Some(lena()),
        readiness: Readiness::Unclear("no criteria".into()),
        ..story("PAY-1")
    });

    assert_eq!(list, WorkList::default());
}

/// On a board without sprints, what stands on the board is up next.
#[test]
fn stories_of_the_backlog_are_not_up_next() {
    use BoardKind::{BacklogColumn, Columns, ColumnsAndBacklog};
    let of = |name: &str, status: &str, sprint| Story {
        status: samples::status(status),
        sprint,
        readiness: Readiness::Ready,
        ..story(name)
    };
    for (board, expected) in [
        (ColumnsAndBacklog, &["PAY-2"][..]),
        (BacklogColumn, &["PAY-2"]),
        (Columns, &["PAY-1", "PAY-2"]),
    ] {
        let first = if board == ColumnsAndBacklog {
            "To Do"
        } else {
            "Backlog"
        };
        let columns = match board {
            BacklogColumn => vec!["Backlog", "To Do", "Done"],
            Columns => vec!["Backlog", "Done"],
            _ => vec!["To Do", "Done"],
        };
        let second = if board == Columns { "Backlog" } else { "To Do" };
        let s = Snapshot {
            board,
            columns: samples::columns(&columns),
            stories: vec![
                of("PAY-1", first, None),
                of("PAY-2", second, Some(ON_BOARD)),
            ],
            ..snapshot()
        };

        let todo = work_list(&s).todo;

        let names: Vec<String> = todo
            .iter()
            .map(|work| match &work.item {
                ItemRef::Story(key) => key.0.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(names, expected, "{board:?}");
        assert!(todo.iter().all(|work| work.reason == "ready"), "{board:?}");
    }
}
