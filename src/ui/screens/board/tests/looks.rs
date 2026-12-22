//! The whole board at different sizes.

use ratatui::style::Modifier;

use super::support::*;
use crate::domain::{Snapshot, Story, samples};

const SEVEN: [&str; 7] = [
    "Inbox",
    "Ready",
    "In Progress",
    "In Review",
    "Testing",
    "Waiting for release",
    "Done",
];

fn seven_columns() -> Snapshot {
    let demo = demo_sprint();
    let mut columns = samples::columns(&SEVEN);
    columns[6] = samples::column("Done", &["Done", "Released"]);
    let stories = demo.stories.into_iter().map(|story| {
        let status = match story.status.name.as_str() {
            "To Do" => samples::status("Ready"),
            _ => story.status.clone(),
        };
        Story { status, ..story }
    });
    Snapshot {
        columns,
        stories: stories.collect(),
        ..demo
    }
}

/// The demo with more cards in progress than fit.
fn busy_sprint() -> Snapshot {
    let demo = demo_sprint();
    let model = &demo.stories[0];
    let more = (201..=212).map(|number| Story {
        key: key(&format!("PAY-{number}")),
        title: format!("Follow-up {number} for the export of long invoices"),
        status: samples::status("In Progress"),
        rank: number,
        ..model.clone()
    });
    Snapshot {
        stories: demo.stories.iter().cloned().chain(more).collect(),
        ..demo
    }
}

#[test]
fn small() {
    insta::assert_snapshot!(Ui::showing(demo_sprint(), SMALL).text());
}

#[test]
fn large() {
    insta::assert_snapshot!(Ui::showing(demo_sprint(), LARGE).text());
}

#[test]
fn at_100_columns() {
    insta::assert_snapshot!(Ui::showing(demo_sprint(), (100, 30)).text());
}

#[test]
fn at_100_columns_with_a_lot_to_say() {
    let snapshot = alarming_sprint("Maximilian Weber", "Jonas");
    insta::assert_snapshot!(Ui::showing(snapshot, (100, 30)).text());
}

#[test]
fn just_below_100_columns_there_is_one_column() {
    let mut ui = Ui::showing(demo_sprint(), (99, 24));
    ui.keys("l");

    assert_eq!(ui.column(), "In Progress 3");
    assert!(ui.shows("PAY-142"));
    assert!(!ui.shows("PAY-155"));
    assert!(ui.shows("To Do 3"));
}

#[test]
fn the_line_at_the_cursor_is_never_dimmed() {
    for size in [SMALL, LARGE] {
        let buffer = Ui::showing(demo_sprint(), size).buffer();
        let place = find(&buffer, "━").expect("one column has the cursor");

        assert!(!buffer[place].modifier.contains(Modifier::DIM), "{size:?}");
    }
}

#[test]
fn small_with_filter() {
    let mut ui = Ui::showing(demo_sprint(), SMALL);
    ui.filter("re");
    insta::assert_snapshot!(ui.text());
}

#[test]
fn large_with_filter() {
    let mut ui = Ui::showing(demo_sprint(), LARGE);
    ui.filter("re");
    insta::assert_snapshot!(ui.text());
}

#[test]
fn small_with_many_cards() {
    let mut ui = Ui::showing(busy_sprint(), SMALL);
    ui.keys("ljjjjj");
    insta::assert_snapshot!(ui.text());
}

#[test]
fn large_with_many_cards() {
    let mut ui = Ui::showing(busy_sprint(), LARGE);
    ui.keys("lG");
    insta::assert_snapshot!(ui.text());
}

#[test]
fn small_with_seven_columns() {
    let mut ui = Ui::showing(seven_columns(), SMALL);
    ui.keys("llll");
    insta::assert_snapshot!(ui.text());
}

#[test]
fn large_with_seven_columns() {
    let ui = Ui::showing(seven_columns(), LARGE);
    insta::assert_snapshot!(ui.text());
}

#[test]
fn the_view_scrolls_sideways_and_counts_what_is_hidden() {
    // Four columns fit into 100.
    let mut ui = Ui::showing(sprint(&SEVEN, &[]), (100, 24));
    assert!(ui.shows("3 more columns →"), "{}", ui.text());
    assert!(!ui.shows("←"));

    ui.keys("llll");
    assert_eq!(ui.column(), "Testing 0");
    assert!(ui.shows("← 1 more column "), "{}", ui.text());
    assert!(ui.shows("2 more columns →"));

    ui.keys("hhh");
    assert_eq!(ui.column(), "Ready 0");
    assert!(ui.shows("← 1 more column "), "it scrolls only when needed");
    ui.keys("lllll");
    assert_eq!(ui.column(), "Done 0");
    assert!(ui.shows("← 3 more columns"));
    assert!(!ui.shows("→"));
}
