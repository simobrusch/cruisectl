//! Pipelines: what failed, waits, runs and passed today.

use cruisectl::domain::{Content, Job, Run, RunState};
use jiff::tz::{Offset, TimeZone};
use ratatui::style::Color;

use super::detail_support::log_of;
use super::lists::*;
use super::support::*;

fn pipelines() -> Ui {
    open(":pipelines", snapshot())
}

fn wide(ui: Ui) -> Ui {
    wide_with(ui, |_| {})
}

/// The same, but GitHub has something else than in the demo.
fn wide_with(mut ui: Ui, change: impl Fn(&mut Content)) -> Ui {
    ui.size = (100, 24);
    ui.read_changed(change);
    ui
}

#[test]
fn it_shows_the_runs_by_what_became_of_them() {
    let ui = pipelines();

    assert_order(
        &ui,
        &[
            "Failed  2",
            "✗  CI",
            "✗  Nightly e2e",
            "Waiting for approval  1",
            "Deploy production",
            "Running  1",
            "#85 PAY-139",
            "Passed today  2",
            "#88 PAY-142",
            "Deploy staging",
        ],
    );
}

#[test]
fn a_row_names_the_job_that_matters_and_the_age() {
    let ui = pipelines();

    for (row, job, age) in [
        ("#90 PAY-148", "unit tests", "4m"),
        ("Nightly e2e", "checkout flow", "6h"),
        ("v2.14.0", "deploy production", "25m"),
        ("#85 PAY-139", "unit tests", "3m"),
        ("#88 PAY-142", "14 jobs", "34m"),
    ] {
        let line = ui.lines().swap_remove(line_of(&ui, row));
        assert!(line.contains(job) && line.ends_with(age), "{line}");
    }
}

#[test]
fn queued_runs_count_as_running_and_cancelled_ones_are_left_out() {
    let mut data = snapshot();
    data.runs[3].state = RunState::Queued;
    data.runs[3].jobs = Some(Vec::new());
    data.runs[0].state = RunState::Cancelled;

    let ui = open(":pipelines", data);

    assert_shows(&ui, &["Failed  1", "Running  1", "queued"]);
    assert!(!ui.shows("PAY-148"));
}

#[test]
fn today_begins_at_midnight_where_you_are() {
    let mut data = snapshot();
    // It is 12:00 in UTC. These passed at 23:30 and 00:30 UTC.
    data.runs[4].at = ago(12 * 60 + 30);
    data.runs[5].at = ago(11 * 60 + 30);

    let in_utc = open(":pipelines", data.clone());
    assert_shows(&in_utc, &["Passed today  1", "Deploy staging"]);

    let east = TimeZone::fixed(Offset::constant(1));
    let in_the_east = open_in(east, ":pipelines", data.clone());
    assert_shows(&in_the_east, &["Passed today  2"]);

    let west = TimeZone::fixed(Offset::constant(-8));
    let in_the_west = open_in(west, ":pipelines", data);
    assert_shows(&in_the_west, &["Passed today  0", "Nothing passed yet."]);
}

#[test]
fn the_cursor_skips_runs_from_before_today() {
    let mut data = snapshot();
    data.runs[4].at = ago(3 * 24 * 60);
    let mut ui = open(":pipelines", data);
    ui.buffer();

    ui.keys("G");

    assert!(cursor_row(&ui).contains("Deploy staging"), "{}", ui.text());
    ui.keys("k");
    assert!(cursor_row(&ui).contains("PAY-139"), "{}", ui.text());
}

#[test]
fn jobs_and_log_lines_are_beside_the_list_from_100_columns() {
    let mut ui = pipelines();
    ui.size = (99, 24);
    assert!(!ui.shows("parse_date_utc FAILED"), "{}", ui.text());

    let ui = wide(ui);

    assert_shows(
        &ui,
        &[
            "shop/billing-api",
            "Fix date parsing",
            "Jobs  2 of 4 passed",
            "✓  build        2m 10s",
            "✗  unit tests   3m 2s",
            "–  integration  cancelled",
            "parse_date_utc FAILED",
            "    expected 2026-03-29T01:00",
        ],
    );
}

#[test]
fn the_details_follow_the_cursor() {
    let mut ui = wide(pipelines());

    ui.keys("j");
    ui.read();

    assert_shows(&ui, &["Timed out waiting for #pay-button"]);
    ui.keys("j");
    assert_shows(&ui, &["deploy production  waiting for approval"]);
}

#[test]
fn in_a_narrow_window_the_panes_take_turns() {
    let mut ui = pipelines();
    ui.buffer();
    assert_shows(&ui, &["Ctrl+w l Right pane"]);

    ui.ctrl('w');
    ui.keys("l");
    ui.read();
    assert_shows(&ui, &["parse_date_utc FAILED", "Ctrl+w h Left pane"]);
    assert!(!ui.shows("Nightly e2e"), "{}", ui.text());
    ui.keys("j");
    ui.read();
    assert_shows(&ui, &["Timed out waiting for #pay-button"]);

    ui.ctrl('w');
    ui.keys("h");
    assert!(cursor_row(&ui).contains("Nightly e2e"), "{}", ui.text());
    ui.ctrl('w');
    ui.keys("l");
    ui.key(ESC);
    assert_shows(&ui, &["Waiting for approval  1"]);
}

#[test]
fn details_that_do_not_fit_show_what_went_wrong() {
    let mut data = snapshot();
    let passed = data.runs[4].known_jobs().to_vec();
    let failed = Job {
        id: 900,
        name: "end to end".into(),
        state: RunState::Failed,
        seconds: None,
        steps: Vec::new(),
    };
    data.runs = vec![Run {
        jobs: Some(passed.into_iter().chain([failed]).collect()),
        ..data.runs[0].clone()
    }];

    let lines = [vec!["line".into(); 99], vec!["the end".into()]].concat();
    let ui = wide_with(open(":pipelines", data), log_of(lines));

    assert_shows(&ui, &["✗  end to end", "14 more passed", "the end"]);
    assert!(!ui.shows("coverage"), "{}", ui.text());
}

#[test]
fn a_run_without_jobs_says_so() {
    let mut data = snapshot();
    data.runs[0].jobs = Some(Vec::new());

    assert_shows(&wide(open(":pipelines", data.clone())), &["No jobs yet."]);
    let long = log_of(vec!["line".into(); 99]);
    let ui = wide_with(open(":pipelines", data), long);
    assert_shows(&ui, &["No jobs yet.", "Log"]);
}

#[test]
fn the_filter_finds_branches_stories_and_people() {
    for (filter, shown) in [
        ("v2.14", "Deploy production"),
        ("pay-139", "#85"),
        ("#88", "PAY-142"),
        ("fix-date", "#90"),
        ("alex", "#90"),
    ] {
        let mut ui = pipelines();
        ui.keys(&format!("/{filter}"));
        assert_shows(&ui, &[shown]);
        assert!(!ui.shows("Nightly e2e"), "{filter}");
    }
}

#[test]
fn a_failure_is_red_and_has_a_cross() {
    let ui = pipelines();
    let y = u16::try_from(line_of(&ui, "✗  Nightly e2e")).expect("a small number");
    let buffer = ui.buffer();

    let cross = (0..80).map(|x| &buffer[(x, y)]).find(|c| c.symbol() == "✗");

    assert_eq!(cross.expect("a cross").fg, Color::Red);
}

#[test]
fn the_first_wide_frame_offers_no_other_pane() {
    let hints = |ui: &Ui| ui.lines().swap_remove(2);
    let mut ui = Ui::showing(snapshot());
    ui.size = (120, 24);
    ui.command(":pipelines");
    let first = hints(&ui);
    assert!(!first.contains("Ctrl+w"), "{first}");

    ui.size = (80, 24);
    let narrow = hints(&ui);
    assert!(narrow.contains("Ctrl+w l"), "{narrow}");
    ui.size = (120, 24);
    let wide = hints(&ui);
    assert!(!wide.contains("Ctrl+w"), "{wide}");
}

/// The failed run with a long branch, a long log and a job with a long name.
fn long_run() -> Ui {
    let mut data = snapshot();
    let run = &mut data.runs[0];
    run.branch = "PAY-148-fix-date-parsing-around-the-change-to-summer-time-in-spring".into();
    run.jobs.as_mut().expect("jobs")[2].name =
        "unit tests on every supported version of the database server".into();
    data.prs[3].title = "Fix date parsing for invoices written on the last Sunday in March".into();
    let log = "    expected the invoice to be dated 2026-03-29 \
               but the parser returned the day before it";
    let log = log_of(vec!["FAILED".into(), log.into()]);
    wide_with(open(":pipelines", data), log)
}

#[test]
fn long_details_are_cut_with_a_mark_and_keep_what_matters() {
    let ui = long_run();
    let details = |text: &str| {
        let line = ui.lines().swap_remove(line_of(&ui, text));
        let (_, details) = line.split_once('│').expect("a pane on the right");
        details.trim().to_string()
    };

    let origin = details("shop/billing-api   ");
    assert!(
        origin.contains("…") && origin.ends_with("4m ago"),
        "{origin}"
    );
    assert!(details("#90 PAY-148   Fix").ends_with('…'));
    let job = details("unit tests on");
    assert!(job.contains("…") && job.ends_with("3m 2s"), "{job}");
}

#[test]
fn long_details_look_tidy() {
    insta::assert_snapshot!("pipelines_long_100x24", long_run().text());
}

#[test]
fn long_log_lines_wrap_and_keep_their_indent() {
    let ui = long_run();
    let first = line_of(&ui, "      expected the invoice");
    let lines = ui.lines();
    let rest = &lines[first + 1];

    let (_, second) = rest.split_once('│').expect("a pane on the right");

    assert!(
        second.starts_with("        ") && !second.starts_with("         "),
        "{second:?}"
    );
    assert_shows(&ui, &["before it"]);
}

#[test]
fn many_cancelled_jobs_leave_room_for_the_log() {
    let mut data = snapshot();
    let job = |name: String, state| Job {
        id: 900,
        name,
        state,
        seconds: None,
        steps: Vec::new(),
    };
    let cancelled = (0..30).map(|n| job(format!("skipped {n}"), RunState::Cancelled));
    let failed = job("lint".into(), RunState::Failed);
    data.runs[0].jobs = Some(cancelled.chain([failed]).collect());
    let ui = wide(open(":pipelines", data.clone()));
    assert_shows(
        &ui,
        &["✗  lint", "–  30 more cancelled", "parse_date_utc FAILED"],
    );

    // Jobs that cannot be summed up are counted at least.
    let failed = (0..30).map(|n| job(format!("shard {n}"), RunState::Failed));
    data.runs[0].jobs = Some(failed.collect());
    let ui = wide(open(":pipelines", data));
    assert_shows(&ui, &["✗  shard 0", " more jobs", "parse_date_utc FAILED"]);
}

#[test]
fn the_kept_filter_shows_in_the_narrow_details_too() {
    let mut ui = pipelines();
    ui.keys("/ci");
    ui.key(ENTER);
    ui.ctrl('w');
    ui.keys("l");
    ui.read();

    assert_shows(&ui, &["parse_date_utc FAILED", "Filter: ci", "1 of 3"]);
}

#[test]
fn a_failure_that_a_newer_run_replaced_is_left_out() {
    let mut data = snapshot();
    let newer = Run {
        id: 70,
        state: RunState::Passed,
        at: ago(1),
        ..data.runs[1].clone()
    };
    data.runs.push(newer.clone());
    let ui = open(":pipelines", data.clone());
    assert_shows(&ui, &["Failed  1", "Passed today  3"]);

    // One that is still running proves nothing.
    data.runs.last_mut().expect("the newer run").state = RunState::Running;
    assert_shows(&open(":pipelines", data), &["Failed  2"]);
}

#[test]
fn jobs_that_nobody_has_read_are_not_shown_as_none() {
    let mut data = snapshot();
    data.runs[0].jobs = None;

    let ui = wide(open(":pipelines", data));

    assert!(ui.shows("Jobs not read yet."), "{}", ui.text());
    assert!(!ui.shows("No jobs yet."), "{}", ui.text());
}
