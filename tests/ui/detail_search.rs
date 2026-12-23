//! Searching in the detail view, and jumping between changes.

use ratatui::style::Modifier;

use cruisectl::domain::RowKind;

use super::detail_support::*;
use super::support::*;

/// What is drawn as a match, cell by cell.
fn marked(ui: &Ui) -> String {
    let buffer = ui.buffer();
    let body = 6..buffer.area.height - 1;
    let cells = body.flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)));
    let marked = cells.filter(|at| {
        let modifier = buffer[*at].modifier;
        modifier.contains(Modifier::REVERSED)
    });
    marked.map(|at| buffer[at].symbol().to_string()).collect()
}

#[test]
fn changes_are_jumped_to_one_after_another() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("]c");
    assert!(cursor(&ui).contains("- ") && cursor(&ui).contains("self.send(&hook).await"));
    ui.keys("]c");
    assert!(cursor(&ui).ends_with('+'), "{}", cursor(&ui));
    ui.keys("]c");
    assert!(cursor(&ui).contains("timeout_seconds = 10"));
    // The last one.
    ui.keys("]c");
    assert!(cursor(&ui).contains("timeout_seconds = 10"));
    ui.keys("[c[c");
    assert!(cursor(&ui).contains("self.send(&hook).await"));
    ui.keys("[c");
    assert!(cursor(&ui).contains("self.send(&hook).await"));
}

#[test]
fn a_change_is_shown_with_its_lines_below() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("]c]c");
    let lines = body(&ui);
    let at = lines.iter().position(|line| line.starts_with('▌'));

    assert!(at.expect("a cursor") < lines.len() - 4, "{}", ui.text());
    assert!(ui.shows("#[tokio::test]"), "{}", ui.text());
}

#[test]
fn a_search_marks_the_matches_and_jumps() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("/ATTEMPT");
    ui.key(ENTER);
    assert!(cursor(&ui).contains("for attempt in"), "{}", ui.text());
    assert_eq!(marked(&ui), "attemptattempt");
    assert!(ui.shows("Search: ATTEMPT   1 of 2"), "{}", ui.text());

    ui.keys("n");
    assert!(cursor(&ui).contains("self.backoff(attempt)"));
    assert!(ui.shows("2 of 2"));
    ui.keys("n");
    assert!(cursor(&ui).contains("for attempt in"));
    ui.keys("N");
    assert!(cursor(&ui).contains("self.backoff(attempt)"));
}

#[test]
fn a_search_that_is_given_up_changes_nothing() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("jj");
    let before = ui.text();
    ui.keys("/timeout");
    assert!(cursor(&ui).contains("timeout_seconds"));
    ui.key(ESC);

    assert_eq!(ui.text(), before);
}

#[test]
fn a_second_search_that_is_given_up_returns_to_the_first_match() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("/attempt");
    ui.key(ENTER);
    let found = cursor(&ui);
    assert!(found.contains("for attempt in"), "{found}");
    ui.keys("/timeout");
    assert_ne!(cursor(&ui), found);
    ui.key(ESC);

    assert_eq!(cursor(&ui), found);
}

#[test]
fn the_top_speaks_of_a_search() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("/");
    assert!(hints(&ui).contains("Keep the search"), "{}", hints(&ui));
    ui.key(ESC);
    ui.key(ESC);
    ui.keys("/");
    assert!(hints(&ui).contains("Keep the filter"), "{}", hints(&ui));
}

#[test]
fn a_search_without_a_match_says_so_and_stays() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("jj");
    let before = cursor(&ui);
    ui.keys("/nowhere");
    ui.key(ENTER);
    assert!(ui.shows("Search: nowhere   no match"), "{}", ui.text());
    ui.keys("nN");

    assert_eq!(cursor(&ui), before);
}

#[test]
fn n_without_a_search_does_nothing() {
    let mut ui = detail(snapshot(), story(142));
    let before = body(&ui);
    ui.keys("nN");

    assert_eq!(body(&ui), before);
}

#[test]
fn a_match_across_wrapped_lines_is_found() {
    let mut ui = detail(snapshot(), story(142));
    // At 80 columns the line breaks after one of these words.
    ui.keys("2/so that customers don't miss events");
    ui.key(ENTER);

    assert!(ui.shows("1 of 1"), "{}", ui.text());
    assert_eq!(marked(&ui), "so that customers don'tmiss events");
}

#[test]
fn a_match_in_the_cut_part_of_a_line_is_found() {
    let end = format!("{} needle", "x".repeat(200));
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read_changed(files(|files| {
        files[0].body = rows(&[(RowKind::Added, Some(1), &end)]);
    }));
    ui.keys("/needle");
    ui.key(ENTER);

    assert!(cursor(&ui).contains("xxx"), "{}", ui.text());
    assert_eq!(marked(&ui), "…");
}

#[test]
fn a_search_follows_to_the_other_tabs() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("/alert");
    ui.key(ENTER);
    ui.keys("2");
    assert!(ui.shows("Search: alert"), "{}", ui.text());
    ui.keys("n");
    assert!(cursor(&ui).to_lowercase().contains("alert"));
}

#[test]
fn the_search_is_cleaned_before_it_is_shown() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("/a\u{202e}b");

    assert!(ui.shows("Search: ab"), "{}", ui.text());
}

#[test]
fn esc_ends_a_kept_search_before_it_closes_the_details() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    ui.read();
    ui.keys("/timeout");
    ui.key(ENTER);
    let found = cursor(&ui);

    ui.key(ESC);
    assert!(!ui.shows("Search:"), "{}", ui.text());
    assert_eq!(marked(&ui), "");
    assert_eq!(cursor(&ui), found, "what was found keeps the cursor");
    ui.key(ESC);
    assert!(ui.shows("list Story"), "{}", ui.text());
}
