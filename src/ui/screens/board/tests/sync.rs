//! What new data does to the board, and what it says without data.

use super::support::*;
use crate::domain::{Snapshot, Sprint, Story};

fn cards(names: &[&str]) -> Snapshot {
    let cards: Vec<(&str, &str)> = names.iter().map(|name| (*name, "A")).collect();
    sprint(&["A", "B"], &cards)
}

#[test]
fn the_cursor_stays_on_its_card() {
    let mut ui = Ui::showing(cards(&["PAY-1", "PAY-2", "PAY-3"]), LARGE);
    ui.keys("j");

    ui.sync(cards(&["PAY-7", "PAY-8", "PAY-3", "PAY-2"]));
    assert_eq!(ui.card().as_deref(), Some("PAY-2"));

    let elsewhere = moved(cards(&["PAY-1", "PAY-2"]), "PAY-2", "B");
    ui.sync(elsewhere);
    assert_eq!(ui.column(), "B 1");
    assert_eq!(ui.card().as_deref(), Some("PAY-2"));
}

#[test]
fn if_its_card_is_gone_the_cursor_takes_the_nearest() {
    let all = cards(&["PAY-1", "PAY-2", "PAY-3"]);
    let mut ui = Ui::showing(all.clone(), LARGE);
    ui.keys("j");

    ui.sync(without(all, "PAY-2"));
    assert_eq!(ui.card().as_deref(), Some("PAY-3"));
    ui.sync(cards(&["PAY-1"]));
    assert_eq!(ui.card().as_deref(), Some("PAY-1"));
    ui.sync(cards(&[]));
    assert_eq!(ui.column(), "A 0");
    assert_eq!(ui.card(), None);
}

#[test]
fn a_column_that_disappears_does_not_take_the_cursor_with_it() {
    let mut ui = Ui::showing(sprint(&["A", "B", "C"], &[]), LARGE);
    ui.keys("ll");

    ui.sync(sprint(&["New", "A", "B", "C"], &[]));
    assert_eq!(ui.column(), "C 0", "it stays in its column");
    ui.sync(sprint(&["A", "B"], &[]));
    assert_eq!(ui.column(), "B 0");
}

#[test]
fn only_the_active_sprint_is_shown_in_rank_order() {
    let snapshot = sprint(
        &["A"],
        &[
            ("PAY-1", "A"),
            ("PAY-2", "A"),
            ("PAY-3", "A"),
            ("PAY-4", "A"),
        ],
    );
    let later = |story| Story { rank: 9, ..story };
    let snapshot = with(snapshot, "PAY-1", later);
    let snapshot = with(snapshot, "PAY-3", |story| Story {
        sprint: None,
        ..story
    });
    let mut ui = Ui::showing(snapshot, LARGE);

    assert_eq!(ui.column(), "A 3");
    let mut order = vec![ui.card()];
    for _ in 0..2 {
        ui.keys("j");
        order.push(ui.card());
    }
    assert_eq!(
        order.into_iter().flatten().collect::<Vec<_>>(),
        ["PAY-2", "PAY-4", "PAY-1"]
    );
}

#[test]
fn without_an_active_sprint_it_says_what_to_do() {
    let snapshot = cards(&["PAY-1"]);
    let sprints = snapshot.sprints.iter().cloned();
    let sprints = sprints.map(|sprint| Sprint {
        active: false,
        ..sprint
    });
    let mut ui = Ui::showing(
        Snapshot {
            sprints: sprints.collect(),
            ..snapshot
        },
        SMALL,
    );

    assert!(ui.shows("No active sprint. Start one with :sprint start, or open :backlog."));
    assert_eq!(ui.keys("jlLH"), []);
}

#[test]
fn without_a_connection_it_points_to_the_demo() {
    let mut data = nothing();
    data.problems = vec!["No connection to Jira yet.".into()];
    let ui = Ui::showing(data, SMALL);

    assert!(ui.shows("No connection to Jira yet. Try: cruisectl --demo"));
}

#[test]
fn a_board_without_columns_says_so() {
    let ui = Ui::showing(sprint(&[], &[]), SMALL);

    assert!(ui.shows("This board has no columns."));
}
