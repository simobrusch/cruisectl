//! What the screen says about a failed run if something is missing, and what its keys
//! and clicks do in the less usual cases.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;

use super::detail_support::*;
use super::failing::*;
use super::lists::{assert_order, assert_shows, open};
use super::support::*;

/// What the Checks tab says, after this change.
fn checks_with(change: impl Fn(&mut Failure)) -> Ui {
    let mut ui = detail(snapshot(), FAILED);
    ui.size = (80, 40);
    ui.read_changed(of_failure(change));
    ui
}

/// The same for the side of Pipelines.
fn side_with(change: impl Fn(&mut Failure)) -> Ui {
    let mut ui = open(":pipelines", snapshot());
    ui.size = (160, 45);
    ui.read_changed(of_failure(change));
    ui
}

fn of_failure(change: impl Fn(&mut Failure)) -> impl Fn(&mut Content) {
    move |content| {
        if let Content::Failure(failure) = content {
            change(failure);
        }
    }
}

/// All three places that tell why a run failed.
fn all_with(change: impl Fn(&mut Failure)) -> Vec<Ui> {
    vec![
        why_with(FAILED, &change),
        checks_with(&change),
        side_with(&change),
    ]
}

/// The text of the screen without its line breaks.
fn flowing(ui: &Ui) -> String {
    let lines = ui.lines();
    let lines = lines
        .iter()
        .map(|line| line.rsplit('│').next().unwrap_or_default());
    lines.map(str::trim).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_guess_about_another_job_says_so() {
    let ui = why_with(FAILED, |failure| {
        for (id, is_sure) in [(101, true), (102, false)] {
            let mut job = failure.jobs[0].clone();
            (job.id, job.name) = (id, format!("shard {id}"));
            job.finding.as_mut().expect("a finding").is_sure = is_sure;
            failure.jobs.push(job);
        }
    });

    let lines = ui.lines();
    let below = |name: &str| {
        let at = lines.iter().position(|line| line.contains(name));
        lines[at.expect("a job") + 1].trim().to_string()
    };
    assert_eq!(below("shard 101"), "parse_date_utc FAILED");
    assert_eq!(below("shard 102"), "Probably: parse_date_utc FAILED");
}

#[test]
fn jobs_that_are_missing_are_told() {
    for (missing, text) in [
        (
            NoJobs::Failed,
            "GitHub didn't send all jobs, so another one may have failed first.",
        ),
        (
            NoJobs::TooMany,
            "This run has too many jobs to read all of them",
        ),
    ] {
        for ui in all_with(|failure| failure.missing = Some(missing)) {
            assert!(flowing(&ui).contains(text), "{}", ui.text());
            assert_shows(&ui, &["parse_date_utc FAILED"]);
        }
    }
}

#[test]
fn annotations_that_are_missing_are_told() {
    for ui in all_with(|failure| failure.jobs[0].lacks_notes = true) {
        let text = "What GitHub noted about this job could not be read";
        assert!(flowing(&ui).contains(text), "{}", ui.text());
    }
}

#[test]
fn a_log_that_is_missing_is_told_beside_the_reason() {
    for ui in all_with(|failure| failure.jobs[0].log.missing = Some(NoLog::Gone)) {
        assert_shows(&ui, &["parse_date_utc FAILED", "is no longer available"]);
    }
}

#[test]
fn an_empty_log_is_called_empty() {
    for lines in [vec![], vec![line(""), line("  ")]] {
        for ui in all_with(|failure| {
            failure.jobs[0].finding = None;
            failure.jobs[0].log.lines.clone_from(&lines);
            failure.jobs[0].log.before = Some(0);
        }) {
            assert!(ui.shows("is empty."), "{}", ui.text());
            assert!(!ui.shows("ends like this") && !ui.shows("End of the log"));
        }
        let ui = log_with(FAILED, |log| log.lines.clone_from(&lines));
        assert_shows(&ui, &["The log is empty."]);
    }

    // Nobody read this one.
    let ui = why_with(FAILED, |failure| failure.jobs.push(other_job(101, "build")));
    assert!(!ui.shows("is empty."), "{}", ui.text());
}

#[test]
fn running_jobs_that_nobody_read_are_told() {
    let unread = with(|snapshot| {
        for run in &mut snapshot.runs {
            run.jobs = None;
        }
    });
    let mut ui = detail(unread, RUNNING);
    ui.size = (80, 40);
    ui.key(ENTER);
    ui.read();

    assert_order(
        &ui,
        &[
            "No job has failed so far.",
            "Still running",
            "Jobs not read yet.",
        ],
    );
}

/// Many tools repeat at the end what failed.
#[test]
fn a_message_that_stands_twice_is_found_by_what_is_around_it() {
    // Without its start, nobody counted the lines.
    for before in [Some(1), None] {
        let mut ui = why_with(FAILED, |failure| failure.jobs[0].log.before = before);
        ui.key(ENTER);
        ui.read_changed(|content| {
            if let Content::Log(log) = content {
                log.lines.extend(numbered(30));
                log.lines.push(line("parse_date_utc FAILED"));
                log.before = before.map(|_| 0);
            }
        });

        assert_order(
            &ui,
            &[
                "running 48 tests",
                "> parse_date_utc FAILED",
                "expected 2026",
            ],
        );
        assert!(cursor(&ui).contains("parse_date_utc FAILED"));
    }
}

/// The same lines stand there twice, so only the number tells them apart.
#[test]
fn the_number_of_the_line_goes_first() {
    let mut ui = why(FAILED);
    ui.key(ENTER);
    ui.read_changed(|content| {
        if let Content::Log(log) = content {
            let again = log.lines.clone();
            log.lines.push(line("a second try"));
            log.lines.extend(again);
        }
    });

    assert_order(&ui, &["> parse_date_utc FAILED", "a second try"]);
}

#[test]
fn a_log_without_its_start_says_so_while_it_grows() {
    let mut ui = why(RUNNING);
    open_row(&mut ui, "● unit tests");
    assert!(!ui.shows("Only the end"), "{}", ui.text());
    ui.key(ESC);
    ui.key(ESC);

    let mut ui = why(RUNNING);
    ui.double_click("● unit tests");
    ui.read_changed(|content| {
        if let Content::Log(log) = content {
            log.before = None;
        }
    });
    ui.keys("g");
    assert_shows(
        &ui,
        &["Only the end of the log is here", "The job still runs."],
    );
}

#[test]
fn an_annotation_is_shown_from_its_first_line() {
    let ui = why_with(FAILED, |failure| {
        let finding = failure.jobs[0].finding.as_mut().expect("a finding");
        finding.from = Source::Annotation;
        finding.text = vec!["error E0308".into(), "the clock went back".into()];
        let line = &mut failure.jobs[0].log.lines[12];
        (line.kind, line.text) = (LineKind::Error, "the clock went back".into());
    });

    assert_order(
        &ui,
        &[
            "Why it failed",
            "error E0308",
            "the clock went back",
            "The log around it",
        ],
    );
}

#[test]
fn new_lines_are_searched_too() {
    let mut ui = why(RUNNING);
    open_row(&mut ui, "● unit tests");
    ui.keys("/needle");
    ui.key(ENTER);
    assert_shows(&ui, &["no match"]);

    let later = now() + jiff::SignedDuration::from_secs(20);
    let (ask, at) = ui.looks_for(later).expect("a question");
    let lines = [numbered(3), vec![line("a needle")]].concat();
    let log = Log {
        lines,
        before: Some(0),
        missing: Some(NoLog::StillRunning),
    };
    let answer = Ok(Box::new(Content::Log(log)));
    ui.app.on_message(ToUi::Look { ask, at, answer });

    assert_shows(&ui, &["1 found"]);
    ui.keys("n");
    assert!(cursor(&ui).contains("a needle"), "{}", ui.text());
}

fn searching() -> Ui {
    let mut ui = log_with(FAILED, |log| {
        log.lines = numbered(30);
        log.lines[4].text = "a needle".into();
    });
    ui.keys("g/");
    ui
}

#[test]
fn a_search_can_be_pasted() {
    let mut ui = searching();

    ui.app.on_paste("needle");

    assert_shows(&ui, &["/needle"]);
    assert!(cursor(&ui).contains("a needle"), "{}", ui.text());
}

#[test]
fn a_click_in_a_search_puts_the_cursor_there() {
    let mut ui = searching();
    ui.keys("dle");

    let (x, y) = ui.place_of("/dle");
    // Right before the first letter.
    ui.mouse(LEFT, (x + 1, y));
    ui.keys("nee");

    assert_shows(&ui, &["/needle"]);
}

#[test]
fn a_click_on_a_line_ends_the_typing() {
    let mut ui = searching();
    ui.keys("needle");

    ui.click("log line 7");
    ui.keys("j");

    assert!(cursor(&ui).contains("log line 8"), "{}", ui.text());
    assert_shows(&ui, &["Search: needle"]);
}

/// What is typed would stand nowhere.
#[test]
fn nothing_can_be_searched_before_it_is_there() {
    let mut ui = detail(snapshot(), FAILED);
    ui.key(ENTER);
    assert!(!ui.shows("Search"), "{}", ui.text());

    ui.keys("/");
    assert_shows(&ui, &["Esc Close"]);
    ui.key(ESC);

    assert_shows(&ui, &["6 Checks"]);
}

#[test]
fn after_the_log_the_reason_is_read_again() {
    let mut ui = why(RUNNING);
    open_row(&mut ui, "● unit tests");

    ui.key(ESC);

    let later = now() + jiff::SignedDuration::from_secs(20);
    let asked = ui.looks_for(later);
    assert!(
        matches!(asked, Some((_, Subject::Failure { .. }))),
        "{asked:?}"
    );
}

#[test]
fn the_name_of_a_step_brings_no_codes_into_the_title() {
    let mut ui = why_with(FAILED, |failure| {
        failure.jobs[0].step.as_mut().expect("a step").name = "a\tb\u{202e}c".into();
    });

    ui.key(ENTER);

    assert_shows(&ui, &["Log of a bc"]);
    assert!(!ui.text().contains('\u{202e}'));
}

#[test]
fn a_message_that_is_cut_beside_the_list_has_a_mark() {
    let mut ui = open(":pipelines", snapshot());
    ui.size = (100, 24);
    ui.read_changed(of_failure(|failure| {
        let finding = failure.jobs[0].finding.as_mut().expect("a finding");
        finding.text = (1..=40).map(|n| format!("row {n} of it")).collect();
    }));

    assert_shows(&ui, &["row 1 of it"]);
    let last = ui.lines().into_iter().rfind(|line| line.contains('…'));
    assert!(
        last.is_some_and(
            |line| line.trim_end().ends_with("│    …") || line.trim_end().ends_with('…')
        ),
        "{}",
        ui.text()
    );
    assert!(!ui.shows("row 40"));
}

/// A guess from an annotation, and nearly everything else is missing.
fn lacks_much(failure: &mut Failure) {
    let mut guess = failure.jobs[0].clone();
    (guess.id, guess.name) = (101, "build".into());
    guess.finding.as_mut().expect("a finding").is_sure = false;
    failure.jobs.push(guess);
    let why = "GitHub doesn't let your login do this: Must have admin rights to Repository.";
    let first = &mut failure.jobs[0];
    first.finding.as_mut().expect("a finding").from = Source::Annotation;
    first.finding.as_mut().expect("a finding").is_sure = false;
    first.lacks_notes = true;
    first.log = Log {
        missing: Some(NoLog::Refused(why.into())),
        ..Log::default()
    };
    failure.missing = Some(NoJobs::Failed);
}

/// A lot is missing, and each of it is told once.
#[test]
fn it_looks_tidy_if_much_is_missing() {
    let mut form = why_with(FAILED, lacks_much);
    let mut checks = checks_with(lacks_much);
    let side = side_with(lacks_much);
    form.size = (80, 24);
    checks.size = (80, 24);

    insta::assert_snapshot!("failure_missing_80x24", form.text());
    insta::assert_snapshot!("failure_missing_checks_80x24", checks.text());
    insta::assert_snapshot!("failure_missing_pipelines_160x45", side.text());
}

/// The notes are on the screen with the whole reason too, so they may go missing here.
#[test]
fn in_a_small_window_the_reason_goes_before_what_is_missing() {
    let mut ui = side_with(lacks_much);
    ui.size = (100, 24);

    assert_order(
        &ui,
        &[
            "src/date.rs:41",
            "parse_date_utc FAILED",
            "2026-03-29T02:00",
        ],
    );
    // There is more to it.
    assert!(ui.lines().iter().any(|line| line.trim_end().ends_with('…')));
}

/// The same row offers both, and neither takes the keys of the other.
#[test]
fn a_run_can_be_read_and_started_again_from_the_same_row() {
    let mut ui = detail(snapshot(), FAILED);
    ui.read();
    ui.right_click("CI");
    assert_shows(&ui, &["Reason (Enter)", "Run again (r)"]);
    ui.click("Reason (Enter)");
    ui.read();
    assert_shows(&ui, &["Why it failed"]);

    ui.key(ESC);
    assert_eq!(ui.keys("r"), []);
    assert_shows(&ui, &["The failed jobs", "All jobs"]);
    assert_eq!(ui.key(ENTER).len(), 1);

    let mut ui = detail(snapshot(), RUNNING);
    ui.right_click("CI");
    assert_shows(&ui, &["Logs (Enter)", "Cancel this run (x)"]);
    ui.click("Logs (Enter)");
    ui.read();
    assert_shows(&ui, &["No job has failed so far."]);
    // Here it would hit a run that is only the title of the screen.
    assert_eq!(ui.keys("xr"), []);
    ui.key(ESC);
    assert_eq!(ui.keys("x").len(), 1);
}

#[test]
fn after_a_new_start_the_logs_are_those_of_the_new_attempt() {
    let again = with(|s| {
        let run = s.runs.iter_mut().find(|run| run.id == 1).expect("a run");
        (run.attempt, run.state) = (2, RunState::Running);
    });
    let mut ui = detail(again, FAILED);
    ui.key(ENTER);

    let at = ui.looks_for(now()).expect("a question").1;
    assert!(
        matches!(
            at,
            Subject::Failure {
                run: 1,
                attempt: 2,
                ..
            }
        ),
        "{at:?}"
    );
}
