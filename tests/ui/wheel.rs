//! The wheel scrolls what is under the pointer, three lines at a time.

use crossterm::event::MouseEventKind::{ScrollDown, ScrollUp};
use cruisectl::domain::{Story, StoryKey};
use cruisectl::protocol::ActionOutcome;

use super::detail_support::show;
use super::lists::{cursor_row, open};
use super::reading::{reading, whole};
use super::support::*;

const MIDDLE: (u16, u16) = (40, 12);

/// The lines of the screen that scroll, without the last one with the place.
fn part(ui: &Ui, from: usize, count: usize) -> Vec<String> {
    ui.lines()[from..from + count].to_vec()
}

#[test]
fn a_list_scrolls_by_three_lines_and_takes_the_cursor_along() {
    for command in [":backlog", ":work"] {
        let mut ui = open(command, long());
        let before = part(&ui, 4, 18);
        assert!(ui.shows("1 of "), "it is cut\n{}", ui.text());

        ui.mouse(ScrollDown, MIDDLE);

        let total = before.len();
        assert_eq!(
            part(&ui, 5, 10)[..],
            before[4..14],
            "{command}\n{}",
            ui.text()
        );
        assert!(!cursor_row(&ui).is_empty(), "{command} {total}");

        ui.mouse(ScrollUp, MIDDLE);
        ui.mouse(ScrollUp, MIDDLE);
        assert_eq!(part(&ui, 4, 1), before[..1], "{command}\n{}", ui.text());
    }
}

/// Who only looks around keeps the item that the keys are for.
#[test]
fn the_cursor_stays_while_its_row_is_in_view() {
    let mut ui = open(":backlog", long());
    ui.keys("jjjjjj");
    let before = cursor_row(&ui);
    ui.mouse(ScrollDown, MIDDLE);
    assert_eq!(cursor_row(&ui), before);
    // The next key goes on from there.
    ui.keys("j");
    ui.keys("k");
    assert_eq!(cursor_row(&ui), before);
}

#[test]
fn a_list_stops_at_both_ends() {
    let mut ui = open(":backlog", long());
    for _ in 0..30 {
        ui.mouse(ScrollDown, MIDDLE);
    }
    let end = ui.text();
    let mut keyed = open(":backlog", long());
    keyed.keys("G");
    assert_eq!(part(&ui, 4, 18).len(), part(&keyed, 4, 18).len());
    assert_eq!(ui.lines()[20], keyed.lines()[20], "{end}");
    for _ in 0..30 {
        ui.mouse(ScrollUp, MIDDLE);
    }
    assert!(part(&ui, 4, 1)[0].contains("Sprint 42"), "{}", ui.text());
}

#[test]
fn a_text_scrolls_by_three_lines() {
    let mut ui = reading(whole(142));
    let before = part(&ui, 4, 18);
    ui.mouse(ScrollDown, MIDDLE);
    let after = part(&ui, 4, 18);
    let without_cursor = |rows: &[String]| -> Vec<String> {
        let clean = rows
            .iter()
            .map(|row| row.replace('▌', " ").trim_end().to_string());
        clean.collect()
    };
    let (before, after) = (without_cursor(&before), without_cursor(&after));
    assert_eq!(after[3..10], before[6..13], "{}", ui.text());
    ui.mouse(ScrollUp, MIDDLE);
    assert_eq!(without_cursor(&part(&ui, 4, 18)), before);
}

/// The other one keeps its place, and the keys stay where they were.
#[test]
fn only_the_pane_under_the_pointer_scrolls() {
    let mut data = snapshot();
    for session in &mut data.sessions {
        let story = &session.story;
        let lines = (1..=200).map(|n| format!("{story} line {n}\n"));
        session.output = lines.collect();
    }
    let mut ui = open(":agents", data);
    ui.size = (160, 45);
    let [left, right] = ["PAY-151 line 200", "PAY-148 line 200"].map(|x| ui.place_of(x));

    ui.mouse(ScrollUp, right);

    assert!(ui.shows("PAY-151 line 200"), "{}", ui.text());
    assert!(!ui.shows("PAY-148 line 198"), "{}", ui.text());
    assert!(ui.shows("PAY-148 line 197"), "{}", ui.text());
    assert!(ui.shows("1 of "), "{}", ui.text());
    // Back at the end, it follows the output again.
    ui.mouse(ScrollDown, right);
    assert_eq!(ui.place_of("PAY-148 line 200"), right);
    assert_eq!(ui.place_of("PAY-151 line 200"), left);
}

#[test]
fn a_column_of_the_board_scrolls_by_a_card() {
    let mut data = snapshot();
    let first = data.stories.iter().find(|s| s.key.0 == "PAY-142").cloned();
    let first = first.expect("a story");
    data.stories.extend((1..=30).map(|n| Story {
        key: StoryKey(format!("PAY-9{n:02}")),
        rank: 1000 + n,
        ..first.clone()
    }));
    let mut ui = open(":board", data.clone());
    ui.size = (160, 45);
    let (x, _) = ui.place_of("In Progress");
    let cursor = ui.place_of("┃");
    assert!(
        x > cursor.0,
        "the cursor is in another column\n{}",
        ui.text()
    );

    ui.mouse(ScrollDown, (x, 20));

    assert!(ui.shows("↑ 1 above"), "{}", ui.text());
    assert_eq!(ui.place_of("┃"), cursor);
    ui.mouse(ScrollUp, (x, 20));
    assert!(!ui.shows("above"), "{}", ui.text());

    // In the column of the cursor, it comes along once it would leave the view.
    ui.click("In Progress");
    for _ in 0..5 {
        ui.mouse(ScrollDown, (x, 20));
    }
    assert!(ui.shows("↑ 5 above"), "{}", ui.text());
    assert!(ui.shows("┃"), "{}", ui.text());
    for _ in 0..9 {
        ui.mouse(ScrollUp, (x, 20));
    }
    assert!(!ui.shows("above"), "{}", ui.text());
    show(&mut ui, data);
    assert!(ui.shows("┃"));
}

#[test]
fn the_help_and_a_long_question_scroll() {
    let mut ui = Ui::demo();
    ui.keys("?");
    ui.mouse(ScrollDown, MIDDLE);
    let mut keyed = Ui::demo();
    keyed.keys("?jjj");
    assert_eq!(ui.text(), keyed.text());

    let ask = || {
        let mut ui = two_on_their_way();
        let lines = (1..=60).map(|n| format!("Line {n}.\n"));
        let text = ActionOutcome::NeedsConfirmation(lines.collect());
        ui.app.on_message(outcome(1, text));
        ui
    };
    let (mut ui, mut keyed) = (ask(), ask());
    // Beside it there is nothing to scroll.
    ui.mouse(ScrollDown, (2, 12));
    assert!(ui.shows("Line 1."), "{}", ui.text());
    ui.mouse(ScrollDown, MIDDLE);
    keyed.keys("jjj");
    assert_eq!(ui.text(), keyed.text());
}

#[test]
fn the_wheel_does_nothing_where_nothing_scrolls() {
    let mut ui = open(":backlog", long());
    let before = ui.text();
    for place in [(5, 0), (5, 1), (5, 2), (5, 23)] {
        assert_eq!(ui.mouse(ScrollDown, place), []);
        assert_eq!(ui.text(), before, "{place:?}");
    }
}
