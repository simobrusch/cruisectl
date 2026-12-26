//! Pipelines: what failed, waits, runs and passed today.

use cruisectl::domain::{Content, Job, Repo, Run, RunState, Snapshot};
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
            "Running  2",
            "Deploy preview",
            "#85 PAY-139",
            "Passed today  3",
            "#88 PAY-142",
            "50m",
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
    let mut data = one_repo();
    data.runs[3].state = RunState::Queued;
    data.runs[3].jobs = Some(Vec::new());
    data.runs[0].state = RunState::Cancelled;

    let ui = open(":pipelines", data);

    assert_shows(&ui, &["Failed  1", "Running  1", "queued"]);
    assert!(!ui.shows("PAY-148"));
}

#[test]
fn today_begins_at_midnight_where_you_are() {
    let mut data = one_repo();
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
    let mut data = one_repo();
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
    let mut ui = open(":pipelines", one_repo());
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
    let mut ui = wide(open(":pipelines", one_repo()));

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

/// The questions about a run name them too, and two runs can look the same otherwise.
#[test]
fn the_details_name_the_run_and_its_attempt() {
    let mut data = snapshot();
    data.runs.truncate(1);
    (data.runs[0].id, data.runs[0].attempt) = (20_412_345_679, 3);

    assert_shows(
        &wide(open(":pipelines", data)),
        &["Run 20412345679, attempt 3   pull request"],
    );
}

#[test]
fn a_run_without_jobs_says_so() {
    let mut data = snapshot();
    data.runs[0].jobs = Some(Vec::new());

    assert_shows(&wide(open(":pipelines", data.clone())), &["No job ran."]);
    let long = log_of(vec!["line".into(); 99]);
    let ui = wide_with(open(":pipelines", data.clone()), long);
    assert_shows(&ui, &["No job ran.", "Log"]);

    data.runs[0].state = RunState::Queued;
    data.runs.truncate(1);
    assert_shows(&wide(open(":pipelines", data)), &["No jobs yet."]);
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
    let mut data = one_repo();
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
    let mut ui = open(":pipelines", one_repo());
    ui.keys("/ci");
    ui.key(ENTER);
    ui.ctrl('w');
    ui.keys("l");
    ui.read();

    assert_shows(&ui, &["parse_date_utc FAILED", "Filter: ci", "1 of 3"]);
}

#[test]
fn a_failure_that_a_newer_run_replaced_is_left_out() {
    let mut data = one_repo();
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
fn a_failure_stays_while_its_commit_only_passed_for_another_event() {
    let mut data = one_repo();
    let newer = Run {
        id: 70,
        state: RunState::Passed,
        event: "push".into(),
        at: ago(1),
        ..data.runs[1].clone()
    };
    assert_ne!(newer.event, data.runs[1].event);
    data.runs.push(newer);

    assert_shows(&open(":pipelines", data.clone()), &["Failed  2"]);
    assert_shows(&open(":work", data), &["Nightly e2e failed on main"]);
}

#[test]
fn two_rows_with_one_name_say_what_started_them() {
    let mut data = one_repo();
    let failed = &data.runs[1];
    assert_eq!(
        (&*failed.workflow, &*failed.event),
        ("Nightly e2e", "schedule")
    );
    let of = |id, event: &str, branch: &str| Run {
        id,
        state: RunState::Passed,
        event: event.into(),
        branch: branch.into(),
        at: ago(1),
        ..failed.clone()
    };
    let other_branch = of(71, "push", "trunk");
    data.runs
        .extend([of(70, "workflow_dispatch", "main"), other_branch]);

    for size in [(80, 24), (100, 24)] {
        let mut ui = open(":pipelines", data.clone());
        ui.size = size;
        for text in ["by schedule", "by hand"] {
            let row = row_of(&ui, &format!("  {text}"));
            assert!(row.contains("Nightly") && row.contains("  main  "), "{row}");
        }
        // Nor do they take the room of the stories.
        assert_shows(&ui, &["#90 PAY-148", "#85 PAY-139", "#88 PAY-142"]);
        // The others are unique without it.
        for text in ["Deploy staging", "trunk"] {
            let row = row_of(&ui, text);
            assert!(!row.contains("push") && !row.contains("by "), "{row}");
        }
    }
    // A long branch is cut before that.
    let mut long = data.clone();
    for run in &mut long.runs {
        if run.branch == "main" {
            run.branch = "release/with-a-name-that-is-longer-than-the-window-is-wide".into();
        }
    }
    for size in [(80, 24), (100, 24)] {
        let mut ui = open(":pipelines", long.clone());
        ui.size = size;
        assert_shows(&ui, &["  by schedule  re", "  by hand  re"]);
    }
    // What is on the screen can be found.
    let mut ui = open(":pipelines", data);
    ui.keys("/by hand");
    assert_shows(&ui, &["  by hand  "]);
    assert!(!ui.shows("by schedule"), "{}", ui.text());
}

#[test]
fn the_same_workflow_of_another_repo_or_another_name_says_nothing_of_it() {
    let mut data = with_repo(one_repo(), "shop/docs");
    let failed = data.runs[1].clone();
    let other = data.runs.last_mut().expect("the run of the other repo");
    other.workflow = failed.workflow.clone();
    other.branch = failed.branch.clone();
    other.event = "push".into();
    data.runs.push(Run {
        id: 71,
        workflow: "Daily e2e".into(),
        event: "push".into(),
        ..failed
    });
    let ui = open(":pipelines", data);
    let nightly = ui.lines().iter().filter(|x| x.contains("Nightly")).count();
    assert_eq!(nightly, 2, "{}", ui.text());
    assert_shows(&ui, &["Daily e2e"]);
    for event in ["by schedule", "push"] {
        assert!(!ui.shows(event), "{}", ui.text());
    }
}

/// GitHub didn't tell what started one of them.
#[test]
fn a_row_without_a_reason_begins_where_the_others_do() {
    let mut data = snapshot();
    data.runs.push(Run {
        id: 70,
        state: RunState::Passed,
        event: String::new(),
        at: ago(1),
        ..data.runs[1].clone()
    });
    let ui = open(":pipelines", data);
    let lines = ui.lines();
    let row = lines.iter().find(|x| x.contains("✓  Nightly e2e"));
    let row = row.expect("the run without a reason");
    assert!(row.contains("billing-api  main"), "{row}");
    assert_shows(&ui, &["billing-api  by schedule  main"]);
}

/// It would only name a difference that nobody sees.
#[test]
fn a_row_does_not_say_what_started_a_run_if_the_other_one_is_gone() {
    let mut data = one_repo();
    let cancelled = Run {
        id: 70,
        state: RunState::Cancelled,
        event: "push".into(),
        at: ago(1),
        ..data.runs[1].clone()
    };
    data.runs.push(cancelled);
    let ui = open(":pipelines", data);
    assert!(ui.shows("Nightly e2e"), "{}", ui.text());
    assert!(!ui.shows("by schedule"), "{}", ui.text());
}

#[test]
fn jobs_that_nobody_has_read_are_not_shown_as_none() {
    let mut data = snapshot();
    data.runs[0].jobs = None;

    let ui = wide(open(":pipelines", data));

    assert!(ui.shows("Jobs not read yet."), "{}", ui.text());
    assert!(!ui.shows("No jobs yet."), "{}", ui.text());
}

/// Another repo than that of the demo, with a run that passed.
fn with_repo(mut data: Snapshot, id: &str) -> Snapshot {
    data.repos.push(Repo {
        id: id.into(),
        ..data.repos[0].clone()
    });
    data.runs.push(Run {
        id: 700,
        repo: id.into(),
        workflow: "Publish".into(),
        branch: "trunk".into(),
        ..data.runs[5].clone()
    });
    data
}

/// Only the runs of its first repo.
fn one_repo() -> Snapshot {
    let mut data = snapshot();
    data.repos.truncate(1);
    let only = data.repos[0].id.clone();
    data.runs.retain(|run| run.repo == only);
    data
}

fn row_of(ui: &Ui, text: &str) -> String {
    ui.lines().swap_remove(line_of(ui, text))
}

#[test]
fn a_row_names_its_repo_if_there_are_several() {
    let ui = open(":pipelines", one_repo());
    assert!(!ui.shows("billing-api"), "{}", ui.text());

    let ui = open(":pipelines", with_repo(one_repo(), "shop/docs"));
    assert!(row_of(&ui, "Publish").contains("docs"), "{}", ui.text());
    assert!(row_of(&ui, "Nightly e2e").contains("billing-api"));
    assert!(!ui.shows("shop/"), "{}", ui.text());

    // The details have less room for the full name then.
    let ui = wide(ui);
    assert_shows(&ui, &["│  billing-api   PAY-148-fix-date"]);

    let ui = open(":pipelines", with_repo(one_repo(), "lena/billing-api"));
    assert!(row_of(&ui, "Publish").contains("lena/billing-api"));
    assert!(row_of(&ui, "Nightly e2e").contains("shop/billing-api"));
}

#[test]
fn hidden_characters_in_the_names_of_github_never_reach_the_terminal() {
    let mut data = with_repo(one_repo(), "shop/do\u{202e}cs");
    let run = data.runs.last_mut().expect("the run of the other repo");
    run.workflow = "Pub\u{202e}lish".into();
    run.branch = "tr\u{202e}unk".into();
    data.repos[1].synced_at = None;
    let ui = open(":pipelines", data);

    let row = row_of(&ui, "Publish");
    assert!(row.contains("docs") && row.contains("trunk"), "{row}");
    assert_shows(&ui, &["! shop/docs was not read yet."]);
    assert!(!ui.text().contains('\u{202e}'), "{}", ui.text());
}

#[test]
fn the_filter_takes_repo_workflow_and_branch_together() {
    let data = with_repo(one_repo(), "shop/docs");
    for (filter, shown) in [
        ("docs", "Publish"),
        ("shop/docs trunk", "Publish"),
        ("trunk publish", "Publish"),
        ("billing nightly", "Nightly e2e"),
        ("DEPLOY v2", "Deploy production"),
    ] {
        let mut ui = open(":pipelines", data.clone());
        ui.keys(&format!("/{filter}"));
        assert_shows(&ui, &[shown]);
        assert_shows(&ui, &["1 of 1"]);
    }
    let mut ui = open(":pipelines", data);
    ui.keys("/docs nightly");
    assert_shows(&ui, &["Nothing matches \"docs nightly\"."]);
}

#[test]
fn the_filter_finds_the_runs_of_a_person() {
    let mut data = one_repo();
    let lena = data.prs.iter().find(|pr| pr.author.name == "Lena");
    let lena = lena.expect("a pull request of Lena").id.clone();
    data.runs[3].pr = Some(lena);
    for (filter, count, hidden) in [
        ("@me", "1 of 2", "Nightly e2e"),
        ("@alex", "1 of 2", "Nightly e2e"),
        ("@lena", "1 of 1", "PAY-148"),
        ("@me 88", "1 of 1", "PAY-148"),
        ("@me @lena", "1 of 3", "Nightly e2e"),
        // The name is not typed yet.
        ("@", "1 of 6", "Nothing matches"),
    ] {
        let mut ui = open(":pipelines", data.clone());
        ui.keys(&format!("/{filter}"));
        assert_shows(&ui, &[count]);
        assert!(!ui.shows(hidden), "{filter}\n{}", ui.text());
    }
}

#[test]
fn the_prompt_names_the_people() {
    let mut ui = pipelines();
    ui.keys("/");

    assert_shows(&ui, &["@name One person   @me Mine"]);
}

#[test]
fn a_run_in_an_unknown_state_is_not_hidden() {
    let mut data = one_repo();
    data.runs[1].state = RunState::Other;
    data.runs[1].jobs = None;

    let ui = open(":pipelines", data);

    assert_shows(&ui, &["Failed  1", "Running  2"]);
    let row = row_of(&ui, "Nightly e2e");
    assert!(row.contains('?') && row.contains("unknown"), "{row}");
}

#[test]
fn a_repo_that_was_never_read_is_named() {
    let mut data = with_repo(one_repo(), "shop/docs");
    data.runs
        .retain(|run| run.repo == "shop/billing-api" && run.state != RunState::Failed);
    data.repos[1].synced_at = None;

    let ui = open(":pipelines", data.clone());
    assert_shows(&ui, &["! shop/docs was not read yet.", "Failed  0"]);
    assert!(!ui.shows("Nothing failed."), "{}", ui.text());
    assert_shows(&ui, &["Not all repos were read."]);

    data.repos[1].synced_at = data.repos[0].synced_at;
    let ui = open(":pipelines", data);
    assert_shows(&ui, &["Nothing failed."]);
    assert!(!ui.shows("not read"), "{}", ui.text());
}

#[test]
fn runs_from_before_are_not_shown_as_all_there_are() {
    let mut data = one_repo();
    data.repos[0].synced_at = None;

    let ui = open(":pipelines", data);

    assert_shows(
        &ui,
        &["! shop/billing-api was not read yet.", "Nightly e2e"],
    );
}

#[test]
fn old_data_of_a_repo_says_so() {
    let mut data = with_repo(one_repo(), "shop/docs");
    data.repos[1].synced_at = Some(ago(9));
    let ui = open(":pipelines", data.clone());
    assert!(!ui.shows("! shop/"), "{}", ui.text());

    data.repos[1].synced_at = Some(ago(130));
    let ui = open(":pipelines", data.clone());
    assert_shows(&ui, &["! shop/docs was last read 2h ago."]);

    let mut both = data.clone();
    both.repos[0].synced_at = Some(ago(30));
    assert_shows(
        &open(":pipelines", both),
        &["! shop/docs was last read 2h ago. 1 more repo is old."],
    );

    data.repos[0].synced_at = None;
    let ui = open(":pipelines", data);
    insta::assert_snapshot!("pipelines_with_old_repos_80x24", ui.text());
    assert_shows(
        &ui,
        &["! shop/billing-api was not read yet. 1 more repo is old."],
    );
}

#[test]
fn runs_that_are_not_worth_a_row_are_not_denied() {
    let mut data = one_repo();
    data.runs.truncate(1);
    data.runs[0].state = RunState::Cancelled;

    let ui = open(":pipelines", data);

    assert_shows(&ui, &["Failed  0", "Nothing failed."]);
    assert!(!ui.shows("No pipeline runs yet."), "{}", ui.text());
}

#[test]
fn no_runs_are_only_claimed_after_an_answer() {
    let mut data = one_repo();
    data.runs.clear();
    assert_shows(
        &open(":pipelines", data.clone()),
        &["No pipeline runs yet."],
    );

    let without_repos = Snapshot {
        repos: Vec::new(),
        ..data.clone()
    };
    let ui = open(":pipelines", without_repos);
    assert_shows(&ui, &["No pipeline runs yet."]);

    data.repos[0].synced_at = None;
    data.github_me = None;
    let ui = open(":pipelines", data.clone());
    assert_shows(&ui, &["Loading..."]);
    assert!(!ui.shows("not read yet"), "{}", ui.text());

    data.problems = vec!["GitHub: You're offline.".into()];
    let ui = open(":pipelines", data);
    assert_shows(&ui, &["No data from GitHub yet."]);
}
