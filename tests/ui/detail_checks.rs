//! That every place tells the same about the checks of a pull request, also about
//! those whose run nobody has read.

use cruisectl::domain::*;

use super::detail_support::*;
use super::support::*;

fn overview(s: Snapshot) -> Ui {
    tab(s, story(133), "1")
}

/// Whether the card of the story says that checks failed.
fn is_red_on_the_board(s: Snapshot) -> bool {
    let mut ui = Ui::showing(s);
    ui.size = (160, 45);
    ui.command(":board");
    ui.keys("/pay-133");
    assert!(ui.shows("PAY-133"), "{}", ui.text());
    ui.shows("checks failed")
}

/// #83 with these runs and checks.
fn with_checks(runs: Vec<Run>, checks: Vec<Check>) -> Snapshot {
    with(|s| {
        let pr = pr_in(s, 83);
        pr.head = Sha("bbb".into());
        pr.checks = checks;
        s.runs.extend(runs);
    })
}

fn job(id: u64, state: RunState) -> Job {
    Job {
        id,
        name: format!("job {id}"),
        state,
        seconds: None,
        steps: Vec::new(),
    }
}

/// Each with the number of failures that the overview counts.
fn failures() -> [(&'static str, Snapshot, &'static str); 10] {
    let of_run = |state| Check {
        workflow: Some("CI".into()),
        workflow_id: Some(7),
        ..check("test", state, Some(502))
    };
    let old = || run_of(501, RunState::Failed, "aaa", 100);
    let with_jobs = |state, jobs: [RunState; 2]| Run {
        jobs: Some(vec![job(1, jobs[0]), job(2, jobs[1])]),
        ..run_of(502, state, "bbb", 10)
    };
    let (passed, running, failed) = (RunState::Passed, RunState::Running, RunState::Failed);
    let of = |event: &str, run| Run {
        event: event.into(),
        ..run
    };
    // GitHub names both jobs as checks, whatever is known about their run.
    let lint = || Check {
        name: "lint".into(),
        ..of_run(CheckState::Failed)
    };
    let by_checks = |runs| with_checks(runs, vec![lint(), of_run(CheckState::Passed)]);
    [
        (
            "the same workflow passed for another event",
            with_checks(
                vec![
                    of("push", run_of(501, failed, "bbb", 100)),
                    of("pull_request", run_of(502, passed, "bbb", 10)),
                ],
                Vec::new(),
            ),
            "✗ 1 failed, 1 passed",
        ),
        (
            "nobody knows the run",
            by_checks(Vec::new()),
            "✗ 1 failed, 1 passed",
        ),
        (
            "nobody has read the jobs of a run that passed",
            by_checks(vec![run_of(502, passed, "bbb", 100)]),
            "✗ 1 failed, 1 passed",
        ),
        (
            "nobody has read the jobs of a run that goes on",
            by_checks(vec![run_of(502, running, "bbb", 100)]),
            "✗ 1 failed, 1 running, 1 passed",
        ),
        (
            "the newer run failed too, but is behind the newest ones",
            with_checks(vec![old()], vec![of_run(CheckState::Failed)]),
            "✗ 1 failed",
        ),
        (
            "the list of its jobs is still empty",
            by_checks(vec![Run {
                jobs: Some(Vec::new()),
                ..run_of(502, running, "bbb", 100)
            }]),
            "✗ 1 failed, 1 running, 1 passed",
        ),
        (
            "another service has no runs",
            with_checks(
                Vec::new(),
                vec![check("Preview", CheckState::TimedOut, None)],
            ),
            "✗ 1 timed out",
        ),
        (
            "a job failed, and others go on",
            with_checks(vec![with_jobs(running, [failed, running])], Vec::new()),
            "✗ 1 failed, 1 running",
        ),
        (
            // GitHub shows such a check as failed too.
            "a job may fail in a run that passes",
            with_checks(vec![with_jobs(passed, [failed, passed])], Vec::new()),
            "✗ 1 failed, 1 passed",
        ),
        (
            "none of the known jobs is the reason",
            with_checks(vec![with_jobs(failed, [passed, passed])], Vec::new()),
            "✗ 1 failed, 2 passed",
        ),
    ]
}

#[test]
fn the_overview_counts_every_failure() {
    for (why, s, counted) in failures() {
        assert_eq!(value(&overview(s), "Checks"), counted, "{why}");
    }
}

/// GitHub lists a job only once it exists.
#[test]
fn passed_jobs_do_not_hide_how_their_run_stands() {
    for (state, counted) in [
        (RunState::Running, "● 1 running, 2 passed"),
        (
            RunState::WaitingForApproval,
            "! 1 waiting for approval, 2 passed",
        ),
        (RunState::Cancelled, "– 1 cancelled, 2 passed"),
        (RunState::Passed, "✓ 2 passed"),
        (RunState::Neutral, "✓ 2 passed"),
    ] {
        let jobs = [1, 2].map(|id| job(id, RunState::Passed));
        let run = Run {
            jobs: Some(jobs.to_vec()),
            ..run_of(502, state, "bbb", 10)
        };
        let ui = overview(with_checks(vec![run], Vec::new()));
        assert_eq!(value(&ui, "Checks"), counted, "{state:?}");
    }
}

/// GitHub may tell about the run and about the pull request at different times, and
/// it doesn't always name the attempt.
#[test]
fn checks_of_an_earlier_attempt_do_not_count() {
    let counted = |attempt, started: Option<i64>, jobs| {
        let run = Run {
            attempt: 2,
            jobs,
            ..run_of(502, RunState::Passed, "bbb", 30)
        };
        let failed = Check {
            attempt,
            at: started.map(ago),
            ..check("lint", CheckState::Failed, Some(502))
        };
        value(&overview(with_checks(vec![run], vec![failed])), "Checks")
    };

    for (attempt, started, text) in [
        (Some(1), Some(20), "✓ 1 passed"),
        (Some(2), Some(20), "✗ 1 failed"),
        (None, Some(31), "✓ 1 passed"),
        (None, Some(30), "✗ 1 failed"),
        (None, None, "✗ 1 failed"),
    ] {
        let was = counted(attempt, started, None);
        assert_eq!(was, text, "{attempt:?} {started:?}");
    }
    // As soon as the jobs are known, they say more.
    let jobs = vec![job(1, RunState::Passed)];
    assert_eq!(counted(Some(2), None, Some(jobs)), "✓ 1 passed");
}

/// Only runs of GitHub Actions can be started again.
#[test]
fn a_cut_off_check_of_another_service_is_not_run_again() {
    for state in [CheckState::Cancelled, CheckState::Stale] {
        let checks = vec![check("Preview", state, None)];
        let ui = overview(with_checks(Vec::new(), checks));
        let hint = value(&ui, "You");
        assert!(hint.starts_with("Look at Preview on GitHub"), "{hint}");
        assert!(!ui.shows("Run again"), "{}", ui.text());
    }
}

#[test]
fn the_author_is_told_about_every_failure() {
    for (why, s, _) in failures() {
        let ui = overview(s);
        assert!(ui.shows("Fix the checks of #83"), "{why}\n{}", ui.text());
    }
}

#[test]
fn a_story_opens_on_the_checks_with_every_failure() {
    for (why, s, _) in failures() {
        assert_eq!(open_tab(&detail(s, story(133))), "6 Checks", "{why}");
    }
}

#[test]
fn the_board_shows_every_failure() {
    for (why, s, _) in failures() {
        assert!(is_red_on_the_board(s), "{why}");
    }
}

#[test]
fn checks_that_are_fine_are_no_failure_anywhere() {
    let states = [CheckState::Passed, CheckState::Skipped, CheckState::Running];
    let checks = states.map(|state| check("Preview", state, None));
    let s = with_checks(Vec::new(), checks.to_vec());

    assert!(!overview(s.clone()).shows("Fix the checks"));
    assert_ne!(open_tab(&detail(s.clone(), story(133))), "6 Checks");
    assert!(!is_red_on_the_board(s));
}

/// The same words as for a run that is known, and once for all of its checks.
#[test]
fn the_overview_says_who_unknown_runs_wait_for() {
    let of_run = |name, state| Check {
        workflow: Some("CI".into()),
        ..check(name, state, Some(900))
    };
    let (passed, running) = (CheckState::Passed, CheckState::Running);
    let cancelled = CheckState::Cancelled;
    for (states, who, what) in [
        ([passed, running], "CI", "Runs for #83"),
        ([CheckState::Waiting, running], "CI", "Runs for #83"),
        (
            [CheckState::Waiting, passed],
            "CI",
            "Waits to start for #83",
        ),
        ([passed, cancelled], "You", "Run again for #83: CI"),
        ([passed, CheckState::Stale], "You", "Run again for #83: CI"),
        ([CheckState::AwaitingApproval, running], "You", "Approve CI"),
        (
            [CheckState::ActionRequired, passed],
            "You",
            "Look at CI on GitHub",
        ),
        ([CheckState::Other, passed], "You", "Look at CI on GitHub"),
        // As with any run that failed, the cancelled job is no work of its own.
        (
            [CheckState::Failed, cancelled],
            "You",
            "Fix the checks of #83",
        ),
    ] {
        let checks = vec![of_run("lint", states[0]), of_run("test", states[1])];
        let ui = overview(with_checks(Vec::new(), checks));
        assert!(
            value(&ui, who).starts_with(what),
            "{states:?}\n{}",
            ui.text()
        );
        let times = body(&ui).iter().filter(|line| line.contains(what)).count();
        assert_eq!(times, 1, "{states:?}\n{}", ui.text());
        assert!(!ui.shows("Go on with the story"), "{}", ui.text());
    }

    let two = ["Preview", "Coverage"].map(|name| check(name, running, None));
    let ui = overview(with_checks(Vec::new(), two.to_vec()));
    assert!(value(&ui, "Preview").starts_with("Runs for #83"));
    assert!(value(&ui, "Coverage").starts_with("Runs for #83"));
}

#[test]
fn a_hint_is_as_old_as_its_reason() {
    let of_run = |name, state, minutes| Check {
        workflow: Some("CI".into()),
        at: Some(ago(minutes)),
        ..check(name, state, Some(900))
    };
    let hint = |state, who| {
        let checks = vec![of_run("lint", state, 20), of_run("test", state, 50)];
        value(&overview(with_checks(Vec::new(), checks)), who)
    };

    // The run started with its first job, and the last failure is the news.
    let running = hint(CheckState::Running, "CI");
    assert!(running.ends_with("50m"), "{running}");
    let failed = hint(CheckState::Failed, "You");
    assert!(failed.ends_with("20m"), "{failed}");
}

/// Two runs with one name on one commit can differ only in that.
#[test]
fn each_run_says_what_started_it() {
    let of = |id, event: &str| Run {
        event: event.into(),
        ..run_of(id, RunState::Passed, "bbb", 10)
    };
    let events = [
        ("push", "passed   push   10m"),
        ("pull_request", "passed   pull request   10m"),
        ("workflow_dispatch", "passed   by hand   10m"),
        ("schedule", "passed   by schedule   10m"),
        ("merge_group", "passed   merge queue   10m"),
        (
            "an_event\u{202e}_of\nlater",
            "passed   an event of later   10m",
        ),
        ("", "passed   10m"),
    ];
    for (event, text) in events {
        let ui = tab(
            with_checks(vec![of(501, event)], Vec::new()),
            story(133),
            "6",
        );
        assert!(ui.shows(text), "{event}: {}", ui.text());
    }
}

/// Nobody has read their runs.
#[test]
fn a_check_without_a_known_run_says_what_started_it_too() {
    let of = |run, state, event: Option<&str>| Check {
        event: event.map(Into::into),
        ..check("test", state, Some(run))
    };
    let checks = vec![
        of(501, CheckState::Failed, Some("push")),
        of(502, CheckState::Passed, Some("workflow_dispatch")),
        of(503, CheckState::Cancelled, None),
    ];
    let ui = tab(with_checks(Vec::new(), checks), story(133), "6");
    for text in [
        "failed   push   1h",
        "passed   by hand   1h",
        "cancelled   1h",
    ] {
        assert!(ui.shows(text), "{}", ui.text());
    }
}
