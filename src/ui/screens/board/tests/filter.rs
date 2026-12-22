//! Filtering the cards.

use crossterm::event::KeyCode;

use super::support::*;
use crate::domain::Snapshot;

fn demo() -> Ui {
    Ui::showing(demo_sprint(), LARGE)
}

#[test]
fn cards_match_by_key_title_and_person() {
    for (filter, card) in [
        ("pay-151", "PAY-151"),
        ("RATE limit", "PAY-151"),
        ("lena", "PAY-129"),
    ] {
        let mut ui = demo();
        ui.filter(filter);

        assert_eq!(ui.card().as_deref(), Some(card), "{filter}");
        assert!(ui.shows(&format!("Filter: {filter}")));
        assert!(ui.shows("1 of 3"));
        assert!(!ui.shows("PAY-155"), "other cards are hidden");
    }
}

#[test]
fn a_description_that_matches_does_not_count() {
    let mut ui = demo();
    ui.filter("summer time");

    assert!(ui.shows("Nothing matches \"summer time\"."));
    assert!(!ui.shows("In Progress"));
}

#[test]
fn clearing_the_filter_returns_to_the_card_from_before() {
    let mut ui = demo();
    ui.keys("j");
    ui.keys("/lena");
    assert_eq!(ui.card().as_deref(), Some("PAY-129"));

    ui.key(KeyCode::Esc);
    assert_eq!(ui.card().as_deref(), Some("PAY-157"));
    assert!(!ui.shows("Filter:"));
}

#[test]
fn a_card_chosen_while_filtering_is_kept() {
    let mut ui = demo();
    ui.filter("e");
    ui.keys("lj");
    let chosen = ui.card();

    ui.key(KeyCode::Esc);
    assert!(!ui.shows("Filter:"), "Esc clears a kept filter");
    assert_eq!(ui.card(), chosen);
}

#[test]
fn a_card_moved_while_filtering_keeps_the_cursor() {
    let mut ui = demo();
    ui.filter("pay-151");
    ui.keys("L");
    ui.sync(moved(demo_sprint(), "PAY-151", "In Review"));

    ui.key(KeyCode::Esc);
    assert_eq!(ui.card().as_deref(), Some("PAY-151"));
}

#[test]
fn keys_do_nothing_while_nothing_matches() {
    let mut ui = demo();
    ui.keys("lj");
    ui.filter("nobody");
    assert_eq!(ui.keys("hkLH"), []);

    ui.key(KeyCode::Esc);
    assert_eq!(ui.card().as_deref(), Some("PAY-151"));
}

#[test]
fn columns_without_a_match_can_be_entered() {
    let mut ui = demo();
    ui.filter("lena");
    ui.keys("h");

    assert_eq!(ui.column(), "In Progress 0 of 3");
    assert!(!ui.shows("No cards"), "there are some, but hidden");
}

#[test]
fn a_moved_card_can_leave_the_filter_without_harm() {
    let mut ui = demo();
    ui.filter("pay-151");
    ui.sync(without(demo_sprint(), "PAY-151"));

    assert!(ui.shows("Nothing matches \"pay-151\"."));
    assert_eq!(ui.keys("HLjk"), []);
}

#[test]
fn spaces_alone_are_no_filter() {
    let mut ui = demo();
    ui.filter("  ");

    assert_eq!(ui.column(), "To Do 3");
    assert!(!ui.shows("Filter:"));
}

#[test]
fn without_cards_a_filter_matches_nothing() {
    let empty = Snapshot {
        stories: Vec::new(),
        ..demo_sprint()
    };
    let mut ui = Ui::showing(empty, SMALL);
    ui.filter("x");

    assert!(ui.shows("Nothing matches \"x\"."));
}
