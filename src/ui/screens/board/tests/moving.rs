//! Moving the cursor and the cards.

use super::support::*;
use crate::domain::{Denied, ItemRef, Right, Snapshot, samples};
use crate::protocol::ActionOutcome;
use crate::ui::Cmd;

fn three_columns() -> Snapshot {
    sprint(
        &["A", "B", "C"],
        &[
            ("PAY-1", "A"),
            ("PAY-2", "A"),
            ("PAY-3", "A"),
            ("PAY-4", "B"),
            ("PAY-5", "C"),
            ("PAY-6", "C"),
            ("PAY-7", "C"),
        ],
    )
}

#[test]
fn the_columns_come_from_the_snapshot() {
    for names in [
        &["Open", "Closed"][..],
        &["One", "Two", "Three", "Four", "Five", "Six", "Seven"][..],
    ] {
        let mut ui = Ui::showing(sprint(names, &[]), (200, 45));

        for name in names {
            assert_eq!(ui.column(), format!("{name} 0"));
            ui.keys("l");
        }
    }
}

#[test]
fn left_and_right_keep_the_row_where_possible() {
    let mut ui = Ui::showing(three_columns(), LARGE);
    assert_eq!(ui.card().as_deref(), Some("PAY-1"));

    ui.keys("jjl");
    assert_eq!(ui.card().as_deref(), Some("PAY-4"), "the only card");
    ui.keys("l");
    assert_eq!(ui.card().as_deref(), Some("PAY-7"), "the third row again");
    ui.keys("l");
    assert_eq!(ui.column(), "C 3", "there is nothing further right");
    ui.keys("hhh");
    assert_eq!(ui.card().as_deref(), Some("PAY-3"));
}

#[test]
fn the_row_is_remembered_across_an_empty_column() {
    let cards = [
        ("PAY-1", "A"),
        ("PAY-2", "A"),
        ("PAY-3", "C"),
        ("PAY-4", "C"),
    ];
    let mut ui = Ui::showing(sprint(&["A", "B", "C"], &cards), LARGE);

    ui.keys("jl");
    assert_eq!(ui.column(), "B 0");
    ui.keys("jk");
    ui.sync(sprint(&["A", "B", "C"], &cards));
    ui.keys("l");
    assert_eq!(ui.card().as_deref(), Some("PAY-4"));
}

#[test]
fn an_empty_column_can_be_entered() {
    let mut ui = Ui::showing(sprint(&["A", "B", "C"], &[("PAY-1", "A")]), LARGE);
    ui.keys("l");

    assert_eq!(ui.column(), "B 0");
    assert_eq!(ui.card(), None);
    assert!(ui.shows("No cards"));
    assert_eq!(ui.keys("HLjkG"), [], "there is no card to move");
}

#[test]
fn the_cursor_moves_within_the_column() {
    let mut ui = Ui::showing(three_columns(), LARGE);

    for (keys, card) in [
        ("k", "PAY-1"),
        ("j", "PAY-2"),
        ("jj", "PAY-3"),
        ("k", "PAY-2"),
        ("gg", "PAY-1"),
        ("G", "PAY-3"),
    ] {
        ui.keys(keys);
        assert_eq!(ui.card().as_deref(), Some(card), "{keys}");
    }
}

#[test]
fn half_a_page_is_half_of_the_visible_cards() {
    let mut ui = Ui::showing(tall_sprint(20), SMALL);
    // Five cards fit.
    ui.ctrl('d');
    assert_eq!(ui.card().as_deref(), Some("PAY-3"));
    ui.ctrl('d');
    assert_eq!(ui.card().as_deref(), Some("PAY-5"));
    ui.ctrl('u');
    assert_eq!(ui.card().as_deref(), Some("PAY-3"));
    ui.keys("G");
    ui.ctrl('d');
    assert_eq!(ui.card().as_deref(), Some("PAY-20"));
}

#[test]
fn a_card_goes_to_the_next_column_and_the_cursor_follows() {
    let mut ui = Ui::showing(three_columns(), LARGE);
    ui.keys("j");

    assert_eq!(ui.keys("L"), [move_to(1, "PAY-2", "B", false)]);
    assert_eq!(
        ui.column(),
        "A 3",
        "nothing moves before the engine says so"
    );
    ui.sync(moved(three_columns(), "PAY-2", "B"));
    assert_eq!(ui.column(), "B 2");
    assert_eq!(ui.card().as_deref(), Some("PAY-2"));

    assert_eq!(ui.keys("H"), [move_to(2, "PAY-2", "A", false)]);
    ui.sync(three_columns());
    assert_eq!(ui.column(), "A 3");
    assert_eq!(ui.card().as_deref(), Some("PAY-2"));
}

#[test]
fn a_card_cannot_leave_the_board() {
    let mut ui = Ui::showing(three_columns(), LARGE);

    assert_eq!(ui.keys("H"), []);
    ui.keys("ll");
    assert_eq!(ui.keys("L"), []);
}

#[test]
fn a_pending_card_is_marked() {
    let mut ui = Ui::showing(three_columns(), LARGE);
    ui.keys("L");
    assert!(!ui.shows("PAY-1 …"), "only the engine knows");

    ui.sync(moved(three_columns(), "PAY-1", "B"));
    assert!(ui.shows("PAY-1 …"), "{}", ui.text());
    assert!(!ui.shows("PAY-2 …"));
}

#[test]
fn a_refused_card_is_back_and_the_reason_is_shown() {
    let mut ui = Ui::showing(three_columns(), LARGE);
    ui.keys("L");
    ui.sync(moved(three_columns(), "PAY-1", "B"));
    ui.sync(three_columns());
    ui.outcome(1, ActionOutcome::Failed("PAY-1 needs a review.".into()));

    assert_eq!(ui.column(), "A 3");
    assert_eq!(ui.card().as_deref(), Some("PAY-1"));
    assert_eq!(ui.bottom(), "PAY-1 needs a review.");
}

#[test]
fn a_colleagues_card_asks_first() {
    let mut ui = Ui::showing(demo_sprint(), LARGE);
    ui.keys("llG");
    assert_eq!(ui.card().as_deref(), Some("PAY-129"));

    assert_eq!(ui.keys("L"), [move_to(1, "PAY-129", "Done", false)]);
    let question = "PAY-129 is Lena's story. Move it anyway?";
    ui.outcome(1, ActionOutcome::NeedsConfirmation(question.into()));
    assert!(ui.shows(question));
    assert_eq!(ui.keys("y"), [move_to(1, "PAY-129", "Done", true)]);
}

#[test]
fn a_card_in_an_unknown_column_stays_visible() {
    let snapshot = sprint(&["A", "B"], &[("PAY-1", "B"), ("PAY-2", "Paused")]);
    let mut ui = Ui::showing(snapshot, LARGE);
    assert_eq!(ui.column(), "B 1");
    assert_eq!(ui.keys("L"), [], "nothing goes into Other");

    ui.keys("l");
    assert_eq!(ui.column(), "Other 1");
    assert_eq!(ui.card().as_deref(), Some("PAY-2"));
    assert_eq!(ui.keys("L"), []);
    assert_eq!(ui.keys("H"), [move_to(1, "PAY-2", "B", false)]);
}

#[test]
fn a_column_shows_the_cards_of_all_its_statuses() {
    let cards = [("PAY-1", "Coding"), ("PAY-2", "Blocked"), ("PAY-3", "Open")];
    let snapshot = Snapshot {
        columns: vec![
            samples::column("Open", &["Open"]),
            samples::column("Doing", &["Coding", "Blocked"]),
        ],
        ..sprint(&[], &cards)
    };
    let mut ui = Ui::showing(snapshot, LARGE);
    assert_eq!(ui.column(), "Open 1");
    let to_the_first = move_to(1, "PAY-3", "Coding", false);
    assert_eq!(ui.keys("L"), [to_the_first]);

    ui.keys("l");
    assert_eq!(ui.column(), "Doing 2");
    assert!(!ui.shows("Other"));
}

#[test]
fn a_column_without_a_status_is_skipped() {
    let snapshot = Snapshot {
        columns: vec![
            samples::column("Ideas", &[]),
            samples::column("A", &["A"]),
            samples::column("Empty", &[]),
            samples::column("B", &["B"]),
            samples::column("Archive", &[]),
        ],
        ..sprint(&[], &[("PAY-1", "A"), ("PAY-2", "B")])
    };
    let mut ui = Ui::showing(snapshot, (200, 45));

    assert_eq!(ui.keys("H"), []);
    assert_eq!(ui.keys("L"), [move_to(1, "PAY-1", "B", false)]);
    ui.keys("ll");
    assert_eq!(ui.keys("L"), []);
    assert_eq!(ui.keys("H"), [move_to(2, "PAY-2", "A", false)]);
}

#[test]
fn columns_with_the_same_name_can_all_be_entered() {
    let mut ui = Ui::showing(sprint(&["A", "A", "B"], &[("PAY-1", "A")]), LARGE);

    ui.keys("ll");
    assert_eq!(ui.column(), "B 0");
}

#[test]
fn the_top_lists_only_moves_that_are_possible() {
    let snapshot = three_columns();
    let mut board = board();
    let filter = Cmd::Filter;
    assert_eq!(
        board.available(&snapshot),
        [
            Cmd::CardRight,
            filter,
            Cmd::NewStory,
            Cmd::Edit,
            Cmd::Sprints
        ]
    );

    board.on_cmd(Cmd::MoveRight, &snapshot);
    assert_eq!(
        board.available(&snapshot),
        [
            Cmd::CardRight,
            filter,
            Cmd::CardLeft,
            Cmd::NewStory,
            Cmd::Edit,
            Cmd::Sprints
        ]
    );
    board.on_cmd(Cmd::MoveRight, &snapshot);
    assert_eq!(
        board.available(&snapshot),
        [
            filter,
            Cmd::CardLeft,
            Cmd::NewStory,
            Cmd::Edit,
            Cmd::Sprints
        ]
    );
    assert_eq!(
        board.available(&nothing()),
        [filter, Cmd::NewStory, Cmd::Sprints]
    );
}

#[test]
fn the_top_says_how_to_clear_a_filter() {
    let snapshot = three_columns();
    let mut board = board();
    board.set_filter("PAY-1");
    assert_eq!(
        board.available(&snapshot),
        [
            Cmd::CardRight,
            Cmd::Filter,
            Cmd::Back,
            Cmd::NewStory,
            Cmd::Edit,
            Cmd::Sprints
        ]
    );

    // Also where the filter hides every card.
    board.on_cmd(Cmd::MoveRight, &snapshot);
    assert_eq!(
        board.available(&snapshot),
        [Cmd::Filter, Cmd::Back, Cmd::NewStory, Cmd::Sprints]
    );
    board.set_filter("nobody");
    assert_eq!(
        board.available(&snapshot),
        [Cmd::Filter, Cmd::Back, Cmd::NewStory, Cmd::Sprints]
    );
}

#[test]
fn a_card_that_cannot_move_says_why() {
    let mut ui = Ui::showing(three_columns(), LARGE);
    ui.keys("H");
    assert!(ui.shows("There is no column to the left."));
    ui.keys("llL");
    assert!(ui.shows("There is no column to the right."));

    let mut ui = Ui::showing(sprint(&["A", "B"], &[("PAY-1", "A")]), LARGE);
    ui.keys("lH");
    assert!(ui.shows("There is no card here."));
    ui.filter("nobody");
    ui.keys("L");
    assert!(ui.shows("There is no card here."));
}

#[test]
fn the_current_item_is_the_card_under_the_cursor() {
    let snapshot = three_columns();
    let mut board = board();
    board.on_cmd(Cmd::MoveDown, &snapshot);

    let current = board.current(&snapshot);
    assert_eq!(current, Some(ItemRef::Story(key("PAY-2"))));
    assert_eq!(board.current(&nothing()), None);
}

#[test]
fn actions_without_permission_are_not_offered() {
    let mut snapshot = three_columns();
    let denied = [Right::Move, Right::Sprints].map(|right| Denied {
        project: "PAY".into(),
        right,
    });
    snapshot.denied = denied.into();
    let mut screen = board();
    screen.on_cmd(Cmd::MoveRight, &snapshot);
    assert_eq!(
        screen.available(&snapshot),
        [Cmd::Filter, Cmd::NewStory, Cmd::Edit]
    );

    let mut ui = Ui::showing(snapshot.clone(), LARGE);
    ui.keys("l");
    for key in ["L", "H"] {
        assert_eq!(ui.keys(key), []);
        assert_eq!(
            ui.bottom(),
            "Your Jira account may not move stories of PAY. Ask a Jira administrator."
        );
    }

    // The board also shows stories of a project where it's allowed.
    snapshot.denied[0].project = "PA".into();
    assert_eq!(screen.available(&snapshot).len(), 5);
}
