//! A number before a key.

use super::lists::*;
use super::support::*;

/// The row of the cursor after these keys.
fn row_after(keys: &str) -> String {
    let mut ui = open(":backlog", snapshot());
    ui.keys(keys);
    cursor_row(&ui)
}

#[test]
fn a_number_repeats_a_move() {
    for (counted, single) in [("3j", "jjj"), ("12j", "jjjjjjjjjjjj"), ("G2k", "Gkk")] {
        assert_eq!(row_after(counted), row_after(single), "{counted}");
    }
    assert_ne!(row_after("3j"), row_after("j"));
    assert_eq!(row_after("999j"), row_after("G"));
    assert_eq!(row_after("99999999999999999999999j"), row_after("G"));
}

#[test]
fn a_number_before_top_or_bottom_is_a_line() {
    for keys in ["3G", "3gg", "jjjjj3G", "G3gg"] {
        assert_eq!(row_after(keys), row_after("jj"), "{keys}");
    }
    assert_eq!(row_after("G1G"), row_after("gg"));
}

/// Neovim moves to the start of the line then, which a list doesn't have.
#[test]
fn a_zero_begins_no_number() {
    assert_eq!(row_after("03j"), row_after("jjj"));
    assert_eq!(row_after("10j"), row_after("jjjjjjjjjj"));
}

/// A number typed by accident must not change several things in Jira.
#[test]
fn a_change_happens_only_once() {
    let mut ui = open(":backlog", snapshot());
    ui.keys("j");
    let once = open(":backlog", snapshot()).keys("jJ");
    assert_eq!(once.len(), 1);

    assert_eq!(ui.keys("5J"), once);
}

#[test]
fn a_number_shows_until_it_is_used_or_given_up() {
    let last_line = |ui: &Ui| {
        let text = ui.text();
        text.trim_end()
            .lines()
            .last()
            .unwrap_or_default()
            .to_string()
    };
    let mut ui = open(":backlog", snapshot());
    let start = cursor_row(&ui);

    ui.keys("12");
    assert!(last_line(&ui).ends_with("12"), "{}", last_line(&ui));
    ui.keys("g");
    assert!(last_line(&ui).ends_with("12g"), "{}", last_line(&ui));
    ui.key(ESC);
    ui.keys("12");
    ui.key(ESC);
    assert!(!last_line(&ui).ends_with("12"), "{}", last_line(&ui));
    ui.keys("j");

    let mut moved = open(":backlog", snapshot());
    moved.keys("j");
    assert_eq!(cursor_row(&ui), cursor_row(&moved));
    assert_ne!(cursor_row(&ui), start);
}

/// In an open story, digits choose its tabs as before, and none begins a number.
#[test]
fn digits_still_open_the_tabs_of_a_story() {
    let mut ui = open(":backlog", snapshot());
    ui.key(ENTER);
    let opened = ui.text();
    ui.keys("7");
    assert_eq!(ui.text(), opened);

    let mut after = |keys: &str| {
        ui.keys(keys);
        ui.text()
    };
    let first = after("1");
    assert_ne!(after("2"), first);
    assert_eq!(after("1"), first);
}
