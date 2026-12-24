//! An undo that Jira has a question about, and the older ones behind it.

use crossterm::event::KeyCode;
use cruisectl::domain::Action;

use super::choosing::{TWO, field, needs, ways};
use super::support::*;

const STILL_FIRST: &str =
    "Nothing was changed. The next undo asks this again, and u there skips it.";

#[test]
fn an_undo_that_is_cancelled_says_how_to_go_on() {
    for question in [ways(2, &TWO), needs(2, vec![field("Reason", &[])]), asks(2)] {
        let mut ui = two_on_their_way();
        ui.app.on_message(question);
        assert_eq!(ui.key(ESC), []);
        assert_eq!(ui.bottom().trim(), STILL_FIRST);
    }
}

#[test]
fn an_undo_can_be_skipped_in_its_question() {
    for question in [ways(2, &TWO), asks(2)] {
        let mut ui = two_on_their_way();
        ui.app.on_message(question);
        assert!(ui.shows("u Skip"), "{}", ui.text());
        // The second half of two quick undos.
        assert_eq!(ui.key_after(399, KeyCode::Char('u')), []);
        assert!(ui.shows("u Skip"), "{}", ui.text());

        assert_eq!(ui.keys("u"), [act(2, Action::SkipUndo, false)]);

        assert!(!ui.shows("u Skip"), "{}", ui.text());
        // The next question is about the undo before it, which only the engine
        // knows.
        ui.app.on_message(ways(2, &TWO));
        let answered = Action::Undo {
            change: 0,
            via: Some("31".into()),
            fields: Vec::new(),
        };
        assert_eq!(ui.keys("1"), [act(2, answered, false)]);
        ui.app.on_message(asks(2));
        assert_eq!(ui.keys("u"), [act(2, Action::SkipUndo, false)]);
        ui.app.on_message(asks(2));
        assert_eq!(ui.keys("y"), [act(2, Action::undo(0), true)]);
    }
}

#[test]
fn an_undo_with_a_text_is_skipped_with_ctrl_u() {
    let mut ui = two_on_their_way();
    ui.app.on_message(needs(2, vec![field("Reason", &[])]));
    assert!(ui.shows("Ctrl+u Skip"), "{}", ui.text());

    assert_eq!(ui.keys("u"), []);
    assert!(!ui.shows("Ctrl+u Skip"), "it deletes the text");
    assert_eq!(ui.ctrl('u'), []);

    assert_eq!(ui.ctrl('u'), [act(2, Action::SkipUndo, false)]);
}

#[test]
fn a_move_has_nothing_to_skip() {
    for question in [ways(1, &TWO), asks(1), needs(1, vec![field("Why", &[])])] {
        let mut ui = two_on_their_way();
        ui.app.on_message(question);
        assert!(!ui.shows("u Skip"), "{}", ui.text());
        assert_eq!(ui.keys("u"), []);
        assert_eq!(ui.ctrl('u'), []);
        assert!(ui.shows("Cancel") || ui.shows("n No"), "{}", ui.text());
    }
}
