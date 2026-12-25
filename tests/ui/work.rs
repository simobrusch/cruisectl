//! My work: what needs you, what agents do, what waits and what is next.

use cruisectl::domain::{Session, SessionState, Snapshot};
use jiff::SignedDuration;

use super::lists::*;
use super::support::*;

/// The rest of the line after the text.
fn after(ui: &Ui, text: &str) -> String {
    let line = ui.lines().swap_remove(line_of(ui, text));
    let (_, rest) = line.split_once(text).expect("the text is in its line");
    rest.trim().to_string()
}

#[test]
fn it_shows_the_four_groups_with_their_counts() {
    let ui = open(":work", snapshot());

    assert_order(
        &ui,
        &[
            "Needs you  6",
            "Agents working  2",
            "Waiting for others  1",
            "To do  1",
        ],
    );
}

#[test]
fn every_row_says_why_and_for_how_long() {
    let ui = open(":work", snapshot());

    for (row, rest) in [
        ("Rename export columns", ["Jonas commented", "8m"]),
        ("Retry failed webhooks", ["your check", "35m"]),
        ("Token refresh", ["your review", "2h"]),
        (
            "Nightly e2e  billing-api",
            ["Nightly e2e failed on main", "6h"],
        ),
        (
            "Deploy production  billin… v2.14.0",
            ["deployment waits", "25m"],
        ),
        ("Add rate limit", ["claude works", "12m"]),
        ("Audit log endpoint", ["waiting for Lena", "5d!"]),
        ("Improve errors", ["unclear", ""]),
        ("Cache customer lookup", ["ready", ""]),
    ] {
        let found = after(&ui, row);
        assert!(
            found.starts_with(rest[0]) && found.ends_with(rest[1]),
            "{row}: {found}"
        );
    }
}

#[test]
fn the_longest_waiting_comes_first() {
    let ui = open(":work", snapshot());

    assert_order(
        &ui,
        &[
            "Nightly e2e failed",
            "PAY-129",
            "PAY-142",
            "PAY-139",
            "PAY-157",
        ],
    );
    assert!(cursor_row(&ui).contains("Nightly e2e"));
}

#[test]
fn a_pull_request_without_a_story_has_its_repo_and_number() {
    let mut data = snapshot();
    data.stories
        .retain(|story| story.key != story_key("PAY-129"));

    let ui = open(":work", data);

    let row = ui.lines().swap_remove(line_of(&ui, "Token refresh"));
    assert!(row.trim_start().starts_with("billing-api#91  "), "{row}");
}

#[test]
fn a_story_that_is_not_loaded_still_has_its_key() {
    let mut data = without_data(snapshot());
    data.sessions = snapshot().sessions;

    assert_shows(&open(":work", data), &["PAY-151  (title not loaded)"]);
}

#[test]
fn long_titles_are_cut_and_the_reasons_stay_aligned() {
    let mut data = snapshot();
    for story in &mut data.stories {
        story.title = format!("{} {}", story.title, "and much more ".repeat(9));
    }

    let ui = open(":work", data);

    let lines = ui.lines();
    let columns: Vec<_> = [
        "Nightly e2e failed on main",
        "your review",
        "claude works",
        "ready",
    ]
    .into_iter()
    .map(|reason| {
        let line = &lines[line_of(&ui, reason)];
        let (before, _) = line.split_once(reason).expect("the reason is there");
        before.chars().count()
    })
    .collect();
    assert!(
        columns.iter().all(|x| *x == columns[0]),
        "{columns:?}\n{}",
        ui.text()
    );
    assert_shows(&ui, &["Token refresh and", "…"]);
}

#[test]
fn an_empty_group_has_one_quiet_line() {
    let ui = open(":work", quiet_snapshot());
    assert_shows(&ui, &["Agents working  0", "No agent is working."]);

    let data = Snapshot {
        sprints: snapshot().sprints,
        ..without_data(snapshot())
    };
    assert_shows(
        &open(":work", data),
        &[
            "Nothing needs you.",
            "No agent is working.",
            "You aren't waiting for anyone.",
            "Nothing left to do.",
        ],
    );
}

#[test]
fn a_filter_leaves_out_groups_without_matches() {
    let mut ui = open(":work", snapshot());

    ui.keys("/lena");
    ui.key(ENTER);

    // The author of the pull request to review, and the one to wait for.
    assert_shows(
        &ui,
        &[
            "Needs you  6, 1 shown",
            "PAY-129",
            "Waiting for others",
            "PAY-133",
        ],
    );
    assert!(!ui.shows("Agents working"), "{}", ui.text());
    ui.keys("n");
    assert!(cursor_row(&ui).contains("PAY-133"));
    ui.keys("N");
    assert!(cursor_row(&ui).contains("PAY-129"));
}

#[test]
fn a_pending_story_is_marked() {
    let mut data = snapshot();
    data.pending = vec![story_key("PAY-155")];

    let ui = open(":work", data);

    assert_shows(&ui, &["PAY-155 …"]);
    assert!(!ui.shows("PAY-157 …"));
}

#[test]
fn the_cursor_follows_an_item_into_another_group() {
    let mut data = snapshot();
    let mut ui = open(":work", data.clone());
    go_to(&mut ui, "PAY-151");

    data.sessions = data
        .sessions
        .into_iter()
        .map(|session| Session {
            state: SessionState::Finished,
            since: now() - SignedDuration::from_secs(20),
            ..session
        })
        .collect();
    receive(&mut ui, data);

    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
    assert!(cursor_row(&ui).contains("your check"));
    assert!(cursor_row(&ui).ends_with("now"), "{}", cursor_row(&ui));
}

#[test]
fn a_long_repo_keeps_the_number_and_leaves_room_for_titles() {
    let mut data = snapshot();
    data.stories
        .retain(|story| story.key != story_key("PAY-129"));
    let pr = data.prs.iter_mut().find(|pr| pr.id.number == 91);
    pr.expect("the pull request").id.repo = "acme/billing-and-invoicing-service".into();

    let ui = open(":work", data);

    let row = ui.lines().swap_remove(line_of(&ui, "Token refresh"));
    assert!(row.starts_with("   billing-and-…#91  Token"), "{row}");
}

#[test]
fn a_waiting_deployment_loses_its_repo_before_its_version() {
    let row = |repo: &str, workflow: &str| {
        let mut data = snapshot();
        data.runs[2].repo = repo.into();
        data.runs[2].workflow = workflow.into();
        let ui = open(":work", data);
        ui.lines().swap_remove(line_of(&ui, "deployment waits"))
    };

    let full = row("billing", "Deploy production");
    assert!(
        full.contains("Deploy production  billing v2.14.0  "),
        "{full}"
    );

    let long_repo = row("billing-and-invoicing-service", "Deploy production");
    assert!(long_repo.contains("Deploy production  bill"), "{long_repo}");
    assert!(long_repo.contains("… v2.14.0  "), "{long_repo}");

    let long_workflow = row("billing-api", &"Deploy everything ".repeat(4));
    assert!(long_workflow.contains("…  v2.14.0  "), "{long_workflow}");
    assert!(!long_workflow.contains("billing"), "{long_workflow}");
}
