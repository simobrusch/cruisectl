//! Tabs that hold arrangements.

use super::split_support::*;
use super::support::*;

/// Two shells in the first tab and one in the second, which is open.
fn two_tabs() -> Split {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("t");
    split.open("coral");
    split
}

#[test]
fn a_new_tab_has_an_arrangement_of_its_own() {
    let mut split = two_tabs();
    assert_eq!(split.titles(), ["coral"], "{}", split.ui.text());
    assert!(!split.is_open("alpha"), "nobody sees it");
    split.window("n");
    assert_eq!(split.titles(), ["alpha", "bravo"]);
    assert!(split.is_open("alpha") && !split.is_open("coral"));
    split.window("p");
    assert_eq!(split.titles(), ["coral"]);
}

#[test]
fn a_pane_moves_to_a_tab_of_its_own() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("T");
    assert_eq!(split.titles(), ["bravo"]);
    split.window("n");
    assert_eq!(split.titles(), ["alpha"]);
}

#[test]
fn a_click_opens_a_tab() {
    let mut split = two_tabs();
    let line = split.ui.lines().swap_remove(3);
    assert!(
        line.contains("1 bravo") || line.contains("1 shell"),
        "{line}"
    );
    let x = line.find("1 ").expect("the first tab");
    split.mouse(LEFT, (u16::try_from(x).expect("narrow"), 3));
    assert_eq!(split.titles(), ["alpha", "bravo"]);
}

#[test]
fn a_tab_closes_with_its_last_pane() {
    let mut split = two_tabs();
    split.window("q");
    assert_eq!(split.titles(), ["alpha", "bravo"]);
    split.window("n");
    assert!(split.ui.shows("There is only one tab."));
}

/// In a story, the usual key is for its own tabs.
#[test]
fn the_tab_key_does_not_change_the_tabs_of_panes() {
    let mut split = two_tabs();
    split.key(TAB);
    assert_eq!(split.titles(), ["coral"]);
}
