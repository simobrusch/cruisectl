//! Log: everything that was done, newest first.

use cruisectl::domain::{Actor, Snapshot, Stage};
use jiff::tz::{Offset, TimeZone};

use super::lists::*;
use super::support::*;

#[test]
fn every_entry_shows_time_actor_action_and_result() {
    let ui = open(":log", with_log(snapshot()));

    for texts in [
        ["11:57", "You", "Move to Done", "PAY-133", "needs one more"],
        ["11:25", "claude", "Finish the work", "PAY-142", "Done"],
        ["11:24", "cruisectl", "Push the branch", "PAY-142", "Done"],
    ] {
        let line = ui.lines().swap_remove(line_of(&ui, texts[2]));
        let mut rest = line.as_str();
        for text in texts {
            let (_, after) = rest
                .split_once(text)
                .unwrap_or_else(|| panic!("{text}: {line}"));
            rest = after;
        }
    }
}

#[test]
fn an_action_on_another_site_names_it() {
    let mut data = with_log(snapshot());
    data.log[1].site = Some("old.atlassian.net".into());

    assert_shows(&open(":log", data), &["Done (on old.atlassian.net)"]);
}

#[test]
fn the_newest_entries_come_first_under_their_day() {
    let mut data = with_log(snapshot());
    data.log.reverse();

    assert_order(
        &open(":log", data),
        &[
            "Today",
            "Move to Done",
            "Add to Sprint 42",
            "Yesterday",
            "Start the story",
            "Thu 5 March",
            "Move up",
        ],
    );
}

#[test]
fn days_and_times_follow_the_time_zone() {
    let west = TimeZone::fixed(Offset::constant(-11));

    let ui = open_in(west, ":log", with_log(snapshot()));

    // 11:57 UTC is 00:57 there, and an hour and a half earlier was yesterday.
    assert_order(&ui, &["Today", "00:57", "Yesterday", "23:25"]);
}

#[test]
fn an_entry_of_another_year_shows_the_year() {
    let mut data = snapshot();
    data.log = vec![log_entry(
        400 * 24 * 60,
        Actor::Me,
        "Move up",
        "PAY-1",
        "Done",
    )];

    assert_shows(&open(":log", data), &["Mon 3 February 2025"]);
}

#[test]
fn the_cursor_stays_on_its_entry_when_new_ones_arrive() {
    let mut data = with_log(snapshot());
    // Two entries of the same moment are still two rows.
    let twin = log_entry(3, Actor::Engine, "Go back", "PAY-133", "Done");
    data.log.insert(0, twin);
    let mut ui = open(":log", data.clone());
    ui.keys("j");
    assert!(cursor_row(&ui).contains("Move to Done"), "{}", ui.text());

    let newest = log_entry(0, Actor::Me, "Move down", "PAY-155", "Done");
    data.log.insert(0, newest);
    receive(&mut ui, data);

    assert!(cursor_row(&ui).contains("Move to Done"), "{}", ui.text());
}

/// The newest action of the list before Jira has answered.
fn with_one_on_its_way() -> Snapshot {
    let mut data = with_log(snapshot());
    data.log[0].stage = Stage::Sent;
    data.log[0].result = String::new();
    data
}

#[test]
fn an_action_on_its_way_reads_as_in_progress() {
    let mut ui = open(":log", with_one_on_its_way());

    assert!(cursor_row(&ui).contains("in progress"), "{}", ui.text());
    ui.keys("/progress");
    assert_shows(&ui, &["Move to Done"]);
    assert!(!ui.shows("Finish the work"));
}

#[test]
fn the_result_takes_the_place_of_in_progress() {
    let mut ui = open(":log", with_one_on_its_way());

    receive(&mut ui, with_log(snapshot()));

    assert!(cursor_row(&ui).contains("needs one more"), "{}", ui.text());
    assert!(!ui.shows("in progress"), "{}", ui.text());
}

#[test]
fn the_filter_finds_actors_and_results() {
    let mut ui = open(":log", with_log(snapshot()));

    ui.keys("/claude");
    assert_shows(&ui, &["Finish the work", "Start the story"]);
    assert!(!ui.shows("Move up"));
    ui.key(ESC);
    ui.keys("/approval");
    assert_shows(&ui, &["Move to Done"]);
    assert!(!ui.shows("Finish the work"));
}

#[test]
fn a_cursor_on_the_first_row_stays_on_the_newest_entry() {
    let mut data = with_log(snapshot());
    let mut ui = open(":log", data.clone());
    let mut arrive = |ui: &mut Ui, what: &str| {
        let entry = log_entry(0, Actor::Me, what, "PAY-155", "Done");
        data.log.insert(0, entry);
        receive(ui, data.clone());
    };

    arrive(&mut ui, "First news");
    assert!(cursor_row(&ui).contains("First news"), "{}", ui.text());

    ui.keys("j");
    arrive(&mut ui, "Second news");
    assert!(cursor_row(&ui).contains("Move to Done"), "{}", ui.text());

    ui.keys("gg");
    arrive(&mut ui, "Third news");
    assert!(cursor_row(&ui).contains("Third news"), "{}", ui.text());
}

#[test]
fn an_entry_found_with_a_filter_keeps_the_cursor() {
    let mut ui = open(":log", with_log(snapshot()));

    ui.keys("/push");
    ui.key(ESC);

    assert!(cursor_row(&ui).contains("Push the branch"), "{}", ui.text());
}

#[test]
fn the_entry_under_the_cursor_shows_its_full_text() {
    let why = "Jira refused: the workflow of this project allows Done only from In Review, \
               and only after the field Tested by is filled in";
    let mut data = with_log(snapshot());
    data.log[1].result = why.into();
    let mut ui = open(":log", data);
    let words = |ui: &Ui| {
        let body = ui.lines().join(" ");
        why.split(' ').filter(|word| body.contains(word)).count()
    };
    assert!(words(&ui) < why.split(' ').count(), "{}", ui.text());

    ui.keys("j");

    assert_eq!(words(&ui), why.split(' ').count(), "{}", ui.text());
    assert_shows(&ui, &["the field Tested by is filled", "Push the branch"]);
    // The next entry is one step away, however many lines there are.
    ui.keys("j");
    assert!(cursor_row(&ui).contains("Push the branch"), "{}", ui.text());
}

#[test]
fn a_long_entry_at_the_end_is_scrolled_into_view() {
    let mut data = snapshot();
    data.log = (0..40)
        .map(|n| log_entry(n, Actor::Me, "Move up", "PAY-160", "Done"))
        .collect();
    data.log[39].result = format!("{}the end", "one more reason ".repeat(12));
    let mut ui = open(":log", data);

    ui.keys("G");

    assert_shows(&ui, &["one more reason", "the end", "40 of 40"]);
    ui.keys("gg");
    assert_shows(&ui, &["Today", "1 of 40"]);
}

#[test]
fn half_pages_reach_all_of_an_entry_taller_than_the_screen() {
    let words: Vec<String> = (0..200).map(|n| format!("reason{n:03}")).collect();
    let mut data = with_log(snapshot());
    data.log[1].result = words.join(" ");
    let mut ui = open(":log", data);
    ui.keys("j");
    let mut seen = ui.text();
    assert!(seen.contains("reason000") && !seen.contains("reason199"));

    while !ui.shows("reason199") {
        let before = ui.text();
        ui.ctrl('d');
        assert_ne!(ui.text(), before, "stuck");
        seen += &ui.text();
    }

    assert!(words.iter().all(|word| seen.contains(word)), "a gap");
    assert_shows(&ui, &["2 of 6"]);
    while !ui.shows("reason000") {
        let before = ui.text();
        ui.ctrl('u');
        assert_ne!(ui.text(), before, "stuck");
    }
    assert_shows(&ui, &["2 of 6"]);
    // The other keys leave the entry as usual.
    ui.keys("j");
    assert!(cursor_row(&ui).contains("Push the branch"), "{}", ui.text());
    ui.keys("k");
    assert_shows(&ui, &["reason000"]);
}
