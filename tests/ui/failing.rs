//! Why a run failed, on the whole screen, and the logs of its steps.

use crossterm::event::MouseEventKind;
use cruisectl::domain::*;

use super::detail_support::*;
use super::lists::{assert_order, assert_shows};
use super::support::*;

pub const FAILED: ItemRef = ItemRef::Run(1);
const NIGHTLY: ItemRef = ItemRef::Run(2);
pub const RUNNING: ItemRef = ItemRef::Run(4);

/// The screen for this run, if GitHub says this about it.
pub fn why_with(item: ItemRef, change: impl Fn(&mut Failure)) -> Ui {
    let mut ui = detail(snapshot(), item);
    ui.size = (80, 40);
    ui.key(ENTER);
    ui.read_changed(|content| {
        if let Content::Failure(failure) = content {
            change(failure);
        }
    });
    ui
}

pub fn why(item: ItemRef) -> Ui {
    why_with(item, |_| {})
}

/// The log of the first job after this change.
pub fn log_with(item: ItemRef, change: impl Fn(&mut Log)) -> Ui {
    let mut ui = why(item);
    ui.key(ENTER);
    ui.read_changed(|content| {
        if let Content::Log(log) = content {
            change(log);
        }
    });
    ui
}

fn log(item: ItemRef) -> Ui {
    log_with(item, |_| {})
}

pub fn line(text: &str) -> LogLine {
    LogLine {
        at: None,
        kind: LineKind::Plain,
        text: text.into(),
    }
}

pub fn numbered(count: usize) -> Vec<LogLine> {
    (1..=count)
        .map(|n| line(&format!("log line {n}")))
        .collect()
}

pub fn other_job(id: u64, name: &str) -> FailedJob {
    FailedJob {
        id,
        name: name.into(),
        step: Some(FailedStep {
            number: 2,
            name: "Compare pages".into(),
        }),
        finding: None,
        lacks_notes: false,
        log: Log::default(),
    }
}

/// Clicks on a row twice and answers what the screen asks then.
pub fn open_row(ui: &mut Ui, text: &str) {
    ui.double_click(text);
    ui.read();
}

#[test]
fn enter_on_a_failed_run_shows_why_and_where() {
    let ui = why(FAILED);

    assert_order(
        &ui,
        &[
            "CI",
            "✗ unit tests",
            "Run tests",
            "Why it failed",
            "src/date.rs:41",
            "parse_date_utc FAILED",
            "expected 2026-03-29T01:00",
            "The log around it",
            "running 48 tests",
            "> parse_date_utc FAILED",
            "test result: FAILED",
        ],
    );
    assert!(!ui.shows("Probably"), "{}", ui.text());
}

#[test]
fn a_guess_says_so_and_is_still_useful() {
    let ui = why(NIGHTLY);

    assert_order(
        &ui,
        &[
            "Probably why it failed",
            "checkout.spec.ts:88",
            "> Timed out waiting",
        ],
    );
}

#[test]
fn an_annotation_stands_before_the_log() {
    let ui = why_with(FAILED, |failure| {
        let finding = failure.jobs[0].finding.as_mut().expect("a finding");
        finding.from = Source::Annotation;
        finding.text = vec!["the clock went back".into(), "twice".into()];
        let line = &mut failure.jobs[0].log.lines[12];
        line.kind = LineKind::Error;
        line.text = "the clock went back".into();
    });

    assert_order(
        &ui,
        &[
            "Why it failed",
            "the clock went back",
            "twice",
            "The log around it",
            "running 48 tests",
        ],
    );
}

#[test]
fn without_a_message_the_end_of_the_log_is_shown() {
    let ui = why_with(FAILED, |failure| {
        failure.jobs[0].finding = None;
        failure.jobs[0].log.lines = numbered(20);
        failure.jobs[0].log.before = Some(80);
    });

    assert_order(
        &ui,
        &[
            "No clear message.",
            "80 lines before",
            "log line 1",
            "log line 20",
        ],
    );
}

#[test]
fn other_failed_jobs_are_named_and_their_logs_open() {
    let mut ui = why_with(FAILED, |failure| {
        let mut read = failure.jobs[0].clone();
        (read.id, read.name) = (101, "build".into());
        let finding = read.finding.as_ref().expect("a finding");
        let at = finding.index_in(&read.log.lines).expect("a message");
        read.log.lines[at].text = "no space left".into();
        failure.jobs.extend([read, other_job(102, "lint")]);
    });
    assert_order(
        &ui,
        &[
            "Other failed jobs",
            "✗ build",
            "no space left",
            "✗ lint",
            "Compare pages",
        ],
    );

    ui.keys("G");
    let step = Subject::Log {
        repo: REPO.into(),
        run: 1,
        job: 102,
        step: Some(2),
    };
    ui.key(ENTER);
    assert_eq!(ui.looks_for(now()).map(|(_, at)| at), Some(step));
}

#[test]
fn enter_again_shows_the_whole_log_at_the_message() {
    let mut ui = log(FAILED);

    assert_shows(&ui, &["unit tests", "Run tests", "parse_date_utc FAILED"]);
    assert!(!ui.shows("Why it failed"), "{}", ui.text());
    assert!(cursor(&ui).contains("parse_date_utc FAILED"));
    ui.keys("g");
    assert!(cursor(&ui).contains("cargo test"), "{}", ui.text());
    ui.keys("G");
    assert!(
        cursor(&ui).contains("Error: Process completed"),
        "{}",
        ui.text()
    );

    ui.key(ESC);
    assert_shows(&ui, &["Why it failed"]);
    ui.key(ESC);
    assert_shows(&ui, &["6 Checks"]);
}

/// A log grows, and the lines in front can be missing.
#[test]
fn the_message_is_found_by_its_text_if_the_count_is_wrong() {
    let ui = log_with(FAILED, |log| {
        let lines = numbered(300).into_iter().chain(log.lines.drain(..));
        log.lines = lines.collect();
        log.before = None;
        log.missing = Some(NoLog::TooLarge);
    });

    assert!(
        cursor(&ui).contains("parse_date_utc FAILED"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_log_without_a_known_message_starts_at_its_end() {
    let mut ui = why_with(FAILED, |failure| {
        failure.jobs = vec![other_job(103, "unit tests")];
    });
    ui.key(ENTER);
    ui.read_changed(|content| {
        if let Content::Log(log) = content {
            log.lines = numbered(300);
        }
    });

    assert!(cursor(&ui).contains("log line 300"), "{}", ui.text());
}

#[test]
fn the_whole_log_can_be_searched() {
    let mut ui = log_with(FAILED, |log| {
        log.lines = numbered(300);
        log.lines[199].text = "a Needle".into();
        log.lines[249].text = "another needle".into();
    });
    ui.keys("g/needle");
    assert_shows(&ui, &["/needle"]);
    assert!(cursor(&ui).contains("a Needle"), "{}", ui.text());

    ui.key(ENTER);
    assert_shows(&ui, &["1 of 2"]);
    ui.keys("n");
    assert!(cursor(&ui).contains("another needle"), "{}", ui.text());
    ui.keys("n");
    assert!(cursor(&ui).contains("a Needle"), "it starts again");
    ui.keys("N");
    assert!(cursor(&ui).contains("another needle"));

    // The first Esc ends only the search.
    ui.key(ESC);
    assert!(
        !ui.shows("of 2") && ui.shows("another needle"),
        "{}",
        ui.text()
    );
    ui.keys("/xyz");
    assert_shows(&ui, &["no match"]);
    ui.key(ESC);
    assert!(
        cursor(&ui).contains("another needle"),
        "back to where it began"
    );
    ui.key(ESC);
    assert_shows(&ui, &["Why it failed"]);
}

#[test]
fn all_of_it_works_with_the_mouse() {
    let mut ui = detail(snapshot(), FAILED);
    ui.size = (80, 40);
    ui.read();
    ui.double_click("CI   failed");
    ui.read();
    assert_shows(&ui, &["Why it failed"]);
    // A click only puts the cursor there.
    ui.click("running 48 tests");
    assert!(cursor(&ui).contains("running 48 tests"), "{}", ui.text());
    assert_shows(&ui, &["Why it failed"]);

    open_row(&mut ui, "running 48 tests");
    assert_shows(&ui, &["Error: Process completed"]);
    ui.click("/ Search");
    ui.keys("expected");
    ui.key(ENTER);
    ui.click("n Next");
    assert!(cursor(&ui).contains("expected 2026"), "{}", ui.text());
    ui.click("Esc");
    ui.click("Esc");
    assert_shows(&ui, &["Why it failed"]);
    ui.click("Enter Whole log");
    assert_shows(&ui, &["Error: Process completed"]);
    ui.click("Esc");
    ui.click("Esc");
    assert_shows(&ui, &["6 Checks"]);
}

#[test]
fn the_wheel_scrolls_a_long_log() {
    let mut ui = log_with(FAILED, |log| log.lines = numbered(300));
    ui.keys("g");

    ui.mouse(MouseEventKind::ScrollDown, (20, 20));

    assert!(cursor(&ui).contains("log line 4"), "{}", ui.text());
}

#[test]
fn a_broken_workflow_file_is_named() {
    let ui = why_with(FAILED, |failure| {
        failure.jobs.clear();
        failure.is_workflow_broken = true;
    });

    assert_shows(
        &ui,
        &[
            "The workflow file is broken",
            "github.com/shop/billing-api/actions/runs/1",
        ],
    );
}

#[test]
fn a_run_without_a_failed_job_is_not_called_fine() {
    let ui = why_with(FAILED, |failure| failure.jobs.clear());

    assert_shows(&ui, &["GitHub names no job that failed.", "actions/runs/1"]);
}

#[test]
fn what_is_missing_is_named() {
    for (missing, in_short, in_log) in [
        (
            NoLog::Gone,
            "The log is no longer available.",
            "The log is no longer available.",
        ),
        (
            NoLog::Failed,
            "The log could not be read.",
            "The log could not be read.",
        ),
        (NoLog::StillRunning, "still runs", "still runs"),
        (NoLog::TooLarge, "too large", "too large"),
        (NoLog::Refused("No right.".into()), "No right.", "No right."),
    ] {
        let mut ui = why_with(FAILED, |failure| {
            failure.jobs[0].log = Log {
                missing: Some(missing.clone()),
                ..Log::default()
            };
            failure.jobs[0].finding = None;
        });
        assert_shows(&ui, &[in_short]);
        assert!(
            !ui.shows("No clear message"),
            "nobody knows that\n{}",
            ui.text()
        );

        ui.key(ENTER);
        ui.read_changed(|content| {
            if let Content::Log(log) = content {
                *log = Log {
                    missing: Some(missing.clone()),
                    ..Log::default()
                };
            }
        });
        assert_shows(&ui, &[in_log]);
    }
}

#[test]
fn a_large_log_says_that_only_its_end_is_here() {
    let mut ui = log_with(FAILED, |log| {
        log.lines = numbered(300);
        log.missing = Some(NoLog::TooLarge);
    });

    ui.keys("g");

    assert_shows(
        &ui,
        &[
            "Only the end of the log is here",
            "actions/runs/1",
            "log line 1",
        ],
    );
}

#[test]
fn a_running_job_shows_its_finished_steps() {
    let mut ui = why(RUNNING);
    assert_shows(
        &ui,
        &["No job has failed so far.", "Still running", "unit tests"],
    );

    open_row(&mut ui, "● unit tests");

    assert_shows(&ui, &["Set up job", "The job still runs."]);
    // More lines can come.
    let later = now() + jiff::SignedDuration::from_secs(20);
    assert!(matches!(
        ui.looks_for(later),
        Some((_, Subject::Log { step: None, .. }))
    ));
}

/// The list of runs can be older than the answer about this one.
#[test]
fn no_job_still_runs_in_a_run_that_is_over() {
    let ui = why_with(RUNNING, |failure| failure.is_running = false);

    assert!(!ui.shows("Still running"), "{}", ui.text());
}

#[test]
fn a_run_that_starts_again_leaves_the_old_failure_on_the_screen() {
    let mut ui = why(FAILED);
    let mut newer = snapshot();
    let run = newer.runs.iter_mut().find(|run| run.id == 1);
    let run = run.expect("the run");
    (run.attempt, run.state) = (run.attempt + 1, RunState::Running);

    show(&mut ui, newer);

    assert_shows(&ui, &["✗ CI   failed", "Why it failed"]);
}

#[test]
fn a_log_that_is_complete_is_read_once() {
    let mut ui = log(FAILED);

    let later = now() + jiff::SignedDuration::from_secs(20);

    assert_eq!(ui.looks_for(later), None);
}

/// Each can have millions of characters.
#[test]
fn the_way_back_keeps_only_the_newest_logs() {
    let jobs: Vec<_> = (101..=104)
        .map(|id| other_job(id, &format!("shard {id}")))
        .collect();
    let mut ui = why_with(FAILED, |failure| failure.jobs.clone_from(&jobs));
    for id in 101..=104 {
        open_row(&mut ui, &format!("shard {id}"));
        ui.key(ESC);
    }

    // It is still there.
    ui.double_click("shard 104");
    assert_eq!(ui.looks_for(now()), None);
    ui.key(ESC);
    ui.double_click("shard 101");
    assert!(ui.looks_for(now()).is_some());
}

#[test]
fn the_checks_tab_names_the_key() {
    for (item, hint) in [(FAILED, "Enter Reason"), (RUNNING, "Enter Logs")] {
        let ui = detail(snapshot(), item);
        assert!(hints(&ui).contains(hint), "{}", hints(&ui));
    }
    let ui = detail(snapshot(), ItemRef::Run(3));
    assert!(!hints(&ui).contains("Enter"), "{}", hints(&ui));
}

#[test]
fn nothing_from_a_log_reaches_the_terminal_as_a_code() {
    let bad = "a\u{1b}]0;title\u{7}b\u{202e}c";
    let ui = why_with(FAILED, |failure| {
        let job = &mut failure.jobs[0];
        job.name = bad.into();
        job.step.as_mut().expect("a step").name = bad.into();
        job.log.lines[0].text = bad.into();
        let finding = job.finding.as_mut().expect("a finding");
        finding.place.as_mut().expect("a place").path = bad.into();
    });
    let log = log_with(FAILED, |log| log.lines[0].text = bad.into());

    for text in [ui.text(), log.text()] {
        assert!(!text.contains(['\u{1b}', '\u{7}', '\u{202e}']), "{text}");
    }
}

type Screen = (&'static str, fn() -> Ui);

#[test]
fn it_looks_tidy() {
    let screens: [Screen; 5] = [
        ("failure", || why(FAILED)),
        ("failure_guess", || why(NIGHTLY)),
        ("failure_others", || {
            why_with(FAILED, |failure| {
                let mut read = failure.jobs[0].clone();
                (read.id, read.name) = (101, "build".into());
                failure.jobs.extend([read, other_job(102, "lint")]);
            })
        }),
        ("failure_log", || log(FAILED)),
        ("failure_search", || {
            let mut ui = log_with(FAILED, |log| {
                log.lines = numbered(300);
                log.lines[150].text = "needle".into();
                log.lines[151].text = "a line that is far too long for a small window ".repeat(5);
            });
            ui.keys("/needle");
            ui.key(ENTER);
            ui
        }),
    ];
    for (name, make) in screens {
        for (width, height) in [(80, 24), (160, 45)] {
            let mut ui = make();
            ui.size = (width, height);
            insta::assert_snapshot!(format!("{name}_{width}x{height}"), ui.text());
        }
    }
}
