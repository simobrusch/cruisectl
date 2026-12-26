use crate::domain::fixtures::*;
use crate::domain::samples::{column, pause};
use crate::domain::*;

fn sprint() -> Sprint {
    Sprint {
        id: 1,
        name: "Sprint 1".into(),
        goal: "Cards".into(),
        ends: Some(jiff::civil::date(2026, 12, 31)),
        active: true,
    }
}

fn reviewed_pr() -> Pr {
    Pr {
        reviewers: vec![review(jonas(), 3)],
        remarks: Some(vec![remark(lena(), 4)]),
        ..pr(1)
    }
}

fn built_run() -> Run {
    let job = Job {
        id: 9,
        name: "build".into(),
        state: RunState::Passed,
        seconds: Some(40),
        steps: Vec::new(),
    };
    Run {
        jobs: Some(vec![job]),
        ..run(1, RunState::Queued)
    }
}

fn log_entry() -> LogEntry {
    LogEntry {
        at: at(5),
        actor: Actor::Agent("claude".into()),
        what: "opened a pull request".into(),
        target: None,
        result: "ok".into(),
        id: None,
        stage: Stage::Finished,
        site: None,
    }
}

#[test]
fn a_snapshot_survives_serialization() {
    let story = Story {
        comments: vec![comment(lena(), 2)],
        readiness: Readiness::TooBig("split it".into()),
        ..story("PAY-1")
    };
    let asking = SessionState::Waiting(Why::asks("Which?"));
    let original = Snapshot {
        sprints: vec![sprint()],
        stories: vec![story],
        denied: vec![Denied {
            project: "PAY".into(),
            right: Right::Plan,
        }],
        github_me: Some(jonas()),
        repos: vec![samples::repo()],
        under_way: vec![ItemRef::Pr(pr_id(1)), ItemRef::Run(1)],
        prs: vec![reviewed_pr()],
        runs: vec![built_run()],
        sessions: vec![session("PAY-1", asking, 4)],
        pending: vec![key("PAY-1")],
        log: vec![log_entry()],
        synced_at: Some(at(6)),
        problems: vec!["GitHub is slow".into()],
        pauses: vec![pause(Some(at(9)))],
        ..snapshot()
    };

    let json = serde_json::to_string(&original).expect("should serialize");
    let copy: Snapshot = serde_json::from_str(&json).expect("should deserialize");

    assert_eq!(copy, original);
}

fn board(columns: Vec<Column>, status: &str) -> (Snapshot, Story) {
    let story = Story {
        status: samples::status(status),
        ..story("PAY-1")
    };
    let stories = vec![story.clone()];
    let board = Snapshot {
        columns,
        stories,
        ..snapshot()
    };
    (board, story)
}

#[test]
fn a_column_holds_stories_of_all_its_statuses() {
    let columns = vec![
        column("Open", &["To Do"]),
        column("Doing", &["Coding", "Blocked"]),
    ];

    for (status, expected) in [("To Do", 0), ("Coding", 1), ("Blocked", 1)] {
        let (board, story) = board(columns.clone(), status);
        assert_eq!(board.column_of(&story), Some(expected), "{status}");
    }
    // The name of a column says nothing about its statuses.
    let (board, story) = board(columns, "Doing");
    assert_eq!(board.column_of(&story), None);
}

#[test]
fn work_is_in_the_column_with_the_usual_name_or_after_the_first_one() {
    let work = |columns: &[(&str, &[&str])]| {
        let columns = columns.iter().map(|(name, all)| column(name, all));
        board(columns.collect(), "To Do").0.column_of_work()
    };
    let todo: (&str, &[&str]) = ("Open", &["To Do"]);
    let ready: (&str, &[&str]) = ("Ready", &["Ready"]);
    let done: (&str, &[&str]) = ("Closed", &["Done"]);

    assert_eq!(
        work(&[todo, ready, ("In Progress ", &["A"]), done]),
        Some(2)
    );
    assert_eq!(work(&[todo, ready, ("in Arbeit", &["A"]), done]), Some(2));
    // No story can get into a column without a status.
    assert_eq!(work(&[todo, ready, ("Doing", &[]), done]), Some(1));
    assert_eq!(work(&[todo, ("Later", &[]), ready, done]), Some(2));
    assert_eq!(work(&[todo, done]), None);
    assert_eq!(work(&[todo]), None);
}

#[test]
fn done_is_the_last_column_with_a_status() {
    let columns = vec![
        column("Archive", &[]),
        column("Open", &["To Do"]),
        column("Closed", &["Done"]),
        column("Someday", &[]),
    ];

    let (board, story) = board(columns, "Done");

    assert_eq!(board.done_column(), Some(2));
    assert!(is_done(&board, &story));
    let (board, story) = self::board(board.columns, "To Do");
    assert!(is_unstarted(&board, &story) && !is_done(&board, &story));
    let (board, story) = self::board(vec![column("Open", &[])], "To Do");
    assert_eq!(board.done_column(), None);
    assert!(!is_done(&board, &story));
}

#[test]
fn ages_alone_are_no_news() {
    let with = |jira, github| Snapshot {
        synced_at: Some(at(jira)),
        repos: vec![Repo {
            synced_at: github,
            ..samples::repo()
        }],
        ..snapshot()
    };
    let old = with(1, None);
    let new = with(2, Some(at(3)));

    assert!(new.shows_the_same(&old));
    let mut copy = old;
    copy.take_ages(&new.ages());
    assert_eq!(copy, new);
    let fewer = Snapshot {
        repos: Vec::new(),
        ..copy
    };
    assert!(!new.shows_the_same(&fewer));
}

#[test]
fn a_team_with_my_id_is_not_me() {
    let of = |is_team, verdict| Review {
        is_team,
        verdict,
        ..review(jonas(), 1)
    };
    let s = Snapshot {
        github_me: Some(jonas()),
        ..snapshot()
    };

    assert!(s.waits_for_my_review(&of(false, Verdict::Waiting)));
    assert!(!s.waits_for_my_review(&of(true, Verdict::Waiting)));
    assert!(!s.waits_for_my_review(&of(false, Verdict::Approved)));
}

#[test]
fn a_list_has_a_name_on_every_board() {
    use BoardKind::{BacklogColumn, Columns, ColumnsAndBacklog, Unclear};
    let sprints = [samples::sprint()];

    let name = |sprint| list_name(sprint, &sprints, BoardKind::Sprints);

    assert_eq!(name(None), "the backlog");
    assert_eq!(name(Some(1)), "Sprint 1");
    assert_eq!(name(Some(7)), "sprint 7");
    let same = [1, 2].map(|id| Sprint {
        id,
        ..samples::sprint()
    });
    assert_eq!(
        list_name(Some(2), &same, BoardKind::Sprints),
        "Sprint 1 (ID 2)"
    );
    assert_eq!(list_name(None, &[], BoardKind::Sprints), "the backlog");
    for board in [Columns, BacklogColumn, Unclear] {
        assert_eq!(list_name(None, &[], board), "the board");
    }
    let apart = |list| list_name(list, &[], ColumnsAndBacklog);
    assert_eq!(apart(None), "the backlog");
    assert_eq!(apart(Some(ON_BOARD)), "the board");
    // A change from before the board got sprints can still be named.
    assert_eq!(name(Some(ON_BOARD)), "the board");
}

#[test]
fn keys_display_as_people_write_them() {
    assert_eq!(key("PAY-1").to_string(), "PAY-1");
    assert_eq!(pr_id(12).to_string(), "shop/pay#12");
}

/// A board with a backlog column, which has the story if the status says so.
fn with_backlog(kind: BoardKind) -> Snapshot {
    Snapshot {
        board: kind,
        columns: samples::columns(&["Backlog", "To Do", "Done"]),
        ..snapshot()
    }
}

#[test]
fn the_column_of_the_backlog_is_no_part_of_the_board() {
    let s = with_backlog(BoardKind::BacklogColumn);

    assert_eq!((s.backlog_column(), s.first_column()), (Some(0), Some(1)));
    assert_eq!(s.done_column(), Some(2));
    let only = Snapshot {
        columns: samples::columns(&["Backlog"]),
        ..s
    };
    assert_eq!((only.first_column(), only.done_column()), (None, None));

    let s = with_backlog(BoardKind::Columns);
    assert_eq!((s.backlog_column(), s.first_column()), (None, Some(0)));
}

#[test]
fn a_story_is_in_the_backlog_by_its_status_or_by_its_list() {
    use BoardKind::{BacklogColumn, Columns, ColumnsAndBacklog, Sprints, Unclear};
    let of = |status: &str, sprint| Story {
        status: samples::status(status),
        sprint,
        ..story("PAY-1")
    };
    for (kind, expected) in [
        (Sprints, [true, false, true, false]),
        (ColumnsAndBacklog, [true, false, true, false]),
        (BacklogColumn, [true, true, false, false]),
        (Columns, [false; 4]),
        (Unclear, [false; 4]),
    ] {
        let s = with_backlog(kind);
        let stories = [
            of("Backlog", None),
            of("Backlog", Some(ON_BOARD)),
            of("To Do", None),
            of("Elsewhere", Some(ON_BOARD)),
        ];
        let found = stories.map(|story| s.is_in_backlog(&story));
        assert_eq!(found, expected, "{kind:?}");
    }
}
