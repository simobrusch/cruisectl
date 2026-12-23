//! An answer that finds the story busy: the user can send it once more.

use crossterm::event::KeyCode;
use cruisectl::domain::Action;
use cruisectl::protocol::{ActionOutcome, ToUi};

use super::choosing::{TWO, field, moved, needs, ways};
use super::support::*;

const BUSY: &str = "PAY-129 is still being changed. Try again in a moment.";

fn busy(id: u64) -> ToUi {
    outcome(id, ActionOutcome::Busy(BUSY.into()))
}

#[test]
fn a_way_can_be_chosen_again() {
    for keys in ["2", "jj"] {
        let mut ui = two_on_their_way();
        ui.app.on_message(ways(1, &TWO));
        let mut sent = ui.keys(keys);
        if sent.is_empty() {
            sent = ui.key(ENTER);
        }
        assert_eq!(sent, moved(Some("32"), &[]));
        assert!(!ui.shows("Which way"), "{}", ui.text());

        ui.app.on_message(busy(1));

        assert_eq!(ui.bottom().trim(), BUSY);
        assert!(ui.shows("Which way should PAY-129 go to Done?"));
        assert!(ui.shows("▌2  Skip the review"), "{}", ui.text());
        assert_eq!(ui.key_after(399, ENTER), [], "it was only just there");
        assert_eq!(ui.key(ENTER), moved(Some("32"), &[]));
    }
}

#[test]
fn fields_keep_what_was_filled_in() {
    let fields = vec![field("Reason", &[]), field("Kind", &["A", "B"])];
    let answers = [("reason", "Paid"), ("kind", "B")];
    let mut ui = two_on_their_way();
    ui.app.on_message(needs(1, fields));
    ui.keys("Paid");
    ui.key(ENTER);
    assert_eq!(ui.keys("2"), moved(None, &answers));

    for _ in 0..2 {
        ui.app.on_message(busy(1));

        assert!(ui.shows("Fill in (1 of 2)"), "{}", ui.text());
        assert!(ui.shows("> Paid"), "{}", ui.text());
        assert_eq!(ui.key(ENTER), []);
        assert!(ui.shows("▌2  B"), "{}", ui.text());
        assert_eq!(ui.key(ENTER), moved(None, &answers));
    }
}

#[test]
fn a_yes_can_be_given_again() {
    let y = KeyCode::Char('y');
    let yes = [act(1, move_story("PAY-129"), true)];
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    assert_eq!(ui.key(y), yes);

    ui.app.on_message(busy(1));

    assert_eq!(ui.bottom().trim(), BUSY);
    assert_eq!(ui.key_after(399, y), []);
    assert!(ui.shows("Question 1?"), "{}", ui.text());
    assert_eq!(ui.key(y), yes);
}

#[test]
fn an_undo_can_be_skipped_again() {
    for question in [ways(2, &TWO), asks(2)] {
        let skip = [act(2, Action::SkipUndo, false)];
        let mut ui = two_on_their_way();
        ui.app.on_message(question);
        assert_eq!(ui.keys("u"), skip);

        ui.app.on_message(busy(2));

        assert_eq!(ui.keys("u"), skip);
        ui.app
            .on_message(failed(2, "There is no older change to undo."));
        assert!(!ui.shows("u Skip"), "{}", ui.text());
    }
}

/// The question that is open must not go away under the fingers.
#[test]
fn the_question_that_is_open_stays_first() {
    let mut ui = two_on_their_way();
    ui.app.on_message(ways(1, &TWO));
    ui.keys("1");
    ui.app.on_message(asks(2));
    ui.keys("k");
    ui.app.on_message(busy(1));

    assert!(ui.shows("Question 2?"), "{}", ui.text());
    ui.key(ESC);
    assert!(ui.shows("▌1  Approve"), "{}", ui.text());
}

#[test]
fn a_first_try_only_says_that_the_story_is_busy() {
    let mut ui = two_on_their_way();

    ui.app.on_message(busy(1));

    assert_eq!(ui.bottom().trim(), BUSY);
    assert!(ui.shows("cursor=0") && !ui.shows("Please confirm"));
}

#[test]
fn the_filled_box_looks_right() {
    let mut ui = two_on_their_way();
    ui.size = (80, 24);
    ui.app.on_message(ways(1, &TWO));
    ui.keys("2");
    ui.app.on_message(busy(1));
    insta::assert_snapshot!("busy_80x24", ui.text());
}
