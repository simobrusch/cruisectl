//! No key goes to a session by mistake, and none becomes a command.

use cruisectl::domain::{How, SessionState};
use cruisectl::protocol::ToUi;

use super::split_support::*;
use super::support::*;

/// Three shells side by side. The first two are chosen, and the user types in
/// both, with the focus in the second one.
fn typing_in_two() -> Split {
    let mut split = Split::columns(LARGE, &["alpha", "bravo", "coral"]);
    split.window("hahalb");
    split.keys("i");
    split.told();
    split
}

#[test]
fn selecting_text_ends_typing_for_all() {
    let mut split = typing_in_two();
    split.drag((60, 10), (70, 12));
    assert!(!split.ui.shows("TYPING"), "{}", split.ui.text());
    // Another chosen pane, which must not go on typing where the user has left.
    split.mouse(LEFT, (10, 10));
    split.mouse(UP, (10, 10));
    assert!(!split.ui.shows("TYPING"), "{}", split.ui.text());
    split.keys("j");
    assert_eq!(split.typed(), text_of(&[]));
}

#[test]
fn a_refused_session_takes_no_keys_for_commands() {
    let mut split = Split::new(LARGE);
    split.window("v");
    split.keys("/coral");
    split.key(ENTER);
    split.ui.keys("i");
    let why = "This shell can not be opened.".to_string();
    let session = id("coral");
    split.ui.app.on_message(ToUi::Refused { session, why });
    split.told();
    let text = split.ui.text();
    assert!(text.contains("ENDED"), "{text}");
    assert!(!text.contains("Waiting for the program"), "{text}");
    // This would open the list and close the pane otherwise.
    split.ctrl('w');
    split.keys("q");
    assert!(split.ui.shows("ENDED"), "{}", split.ui.text());
    split.key(ESC);
    assert!(!split.ui.shows("ENDED"), "{}", split.ui.text());
}

#[test]
fn a_program_that_has_ended_passes_no_typing_on() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.keys("i");
    let mut data = with_shells(6);
    data.shells[1].state = SessionState::Ended(How::Stopped);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    let session = id("bravo");
    split.ui.app.on_message(ToUi::SessionEnded { session });
    split.tick();
    split.mouse(LEFT, (10, 20));
    split.mouse(UP, (10, 20));
    split.told();
    assert!(!split.ui.shows("TYPING"), "{}", split.ui.text());
    split.keys("j");
    assert_eq!(split.typed(), text_of(&[]));
}
