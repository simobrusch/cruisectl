//! The offer to undo the latest change: in the message after it, in the list of a
//! right click, and behind the key.

use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi, UndoOffer};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;

use super::detail_support::show;
use super::lists::open;
use super::new_story_support::{answer, asked};
use super::support::*;
use super::terminal_support::Running;

const WHAT: &str = "PAY-158 to In Progress";
const DONE: &str = "Moved PAY-158 to In Progress.";

fn told(id: u64, text: &str) -> ToUi {
    outcome(id, ActionOutcome::Done(text.into()))
}

/// A card was moved with the key, which was the action with the number 1.
fn moving() -> Ui {
    let mut ui = open(":board", snapshot());
    ui.size = (160, 45);
    ui.click("PAY-158");
    assert_eq!(ui.keys("L").len(), 1);
    ui
}

/// The engine has told how it ended.
fn moved() -> Ui {
    let mut ui = moving();
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(told(1, DONE));
    ui
}

#[test]
fn the_offer_names_the_story() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = moved();
        ui.size = size;
        let text = " Moved PAY-158 to In Progress.   u Undo: PAY-158 to In Progress";
        assert_eq!(ui.bottom(), text);

        assert_eq!(ui.keys("u"), [act(2, undo(), false)], "it asks nothing");

        assert_eq!(ui.bottom(), "");
        ui.app.on_message(ToUi::CanUndo(None));
        ui.app
            .on_message(told(2, "Undone: moved PAY-158 to To Do."));
        assert_eq!(ui.bottom(), " Undone: moved PAY-158 to To Do.");
    }
}

#[test]
fn a_click_on_the_offer_undoes_that_change() {
    let mut ui = moved();
    assert_eq!(ui.click("Moved PAY-158"), [], "this part is only to read");

    for text in ["u Undo: PAY-158", ".   u"] {
        let mut ui = moved();
        let effects = ui.click(text);
        let undone = text.starts_with('u').then(|| act(2, undo(), false));
        assert_eq!(effects, undone.into_iter().collect::<Vec<_>>(), "{text}");
    }
}

#[test]
fn a_change_refused_in_part_can_be_undone_by_click() {
    let mut ui = moving();
    ui.app.on_message(can_undo(1, "PAY-160 to Sprint 43"));
    ui.app.on_message(failed(
        1,
        "PAY-161: It is locked. Moved PAY-160 to Sprint 43.",
    ));

    assert!(ui.shows("PAY-161: It is locked."), "{}", ui.bottom());
    let effects = ui.click("Undo: PAY-160 to Sprint 43");

    assert_eq!(effects, [act(2, undo(), false)]);
}

/// The change before it can still be undone, but this message isn't about that.
#[test]
fn a_change_that_moved_nothing_offers_no_undo() {
    let mut ui = moving();
    ui.app.on_message(can_undo(0, "PAY-155 to Done"));
    ui.app.on_message(told(1, DONE));

    assert_eq!(ui.bottom(), format!(" {DONE}"));
}

#[test]
fn a_failed_change_offers_no_undo() {
    let mut ui = moving();
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(ToUi::CanUndo(None));
    ui.app.on_message(failed(1, "Not now."));

    assert_eq!(ui.bottom(), " Not now.");
}

/// While the message is there, the engine can find out more.
#[test]
fn an_offer_that_is_gone_leaves_the_message() {
    let mut ui = moved();
    let place = ui.place_of("Undo: PAY-158");

    ui.app.on_message(ToUi::CanUndo(None));

    assert_eq!(ui.bottom(), format!(" {DONE}"));
    assert_eq!(ui.mouse(LEFT, place), []);
}

#[test]
fn the_list_of_a_right_click_offers_the_undo() {
    let mut ui = moved();
    ui.right_click("PAY-155");
    assert!(
        ui.shows("Undo: PAY-158 to In Progress (u)"),
        "{}",
        ui.text()
    );
    // Its number says what it is for, whatever else is new.
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-155");
    show(&mut ui, data);

    let effects = ui.click("Undo: PAY-158 to In Progress (u)");

    assert_eq!(effects, [act(2, undo(), false)]);
}

#[test]
fn without_an_offer_the_list_has_no_undo() {
    let mut ui = moving();
    ui.right_click("PAY-155");
    assert!(ui.shows("Card right ("), "{}", ui.text());
    assert!(!ui.shows("Undo"), "{}", ui.text());
}

/// The engine says why it refuses the older one.
#[test]
fn the_list_sends_the_number_that_it_was_opened_with() {
    let mut ui = moved();
    ui.right_click("PAY-155");
    let newer = UndoOffer {
        change: CHANGE + 1,
        request: 9,
        what: "PAY-1 to Done".into(),
    };
    ui.app.on_message(ToUi::CanUndo(Some(newer)));

    let effects = ui.click("Undo: PAY-158");

    assert_eq!(effects, [act(2, undo(), false)]);
}

/// It would take back less than it said.
#[test]
fn an_undo_that_means_something_else_by_now_is_not_sent() {
    let mut ui = moving();
    ui.app
        .on_message(can_undo(1, "the last changes of PAY-158"));
    ui.right_click("PAY-155");
    ui.app.on_message(can_undo(1, WHAT));

    assert_eq!(ui.click("Undo: the last changes of PAY-158"), []);

    let changed = " This has changed, so nothing was done.";
    assert_eq!(ui.bottom(), changed);
}

#[test]
fn a_double_click_undoes_only_once() {
    let mut ui = moved();
    assert_eq!(ui.double_click("Undo: PAY-158"), [act(2, undo(), false)]);
}

#[test]
fn without_an_offer_nothing_is_sent() {
    let mut ui = open(":board", snapshot());
    assert_eq!(ui.keys("u"), []);
    assert_eq!(ui.bottom(), " Nothing to undo.");

    // Nobody knows yet what became of this one.
    let mut ui = moving();
    assert_eq!(ui.keys("u"), []);
    let text = " A change is still on its way. Try again in a moment.";
    assert_eq!(ui.bottom(), text);
}

#[test]
fn the_offer_goes_with_the_engine() {
    let mut ui = moved();

    ui.app.on_message(ToUi::Bye);

    assert_eq!(ui.keys("u"), []);
    assert!(ui.shows("The engine isn't running."), "{}", ui.bottom());
    ui.app.on_message(same_version());
    assert_eq!(ui.keys("u"), []);
    assert_eq!(ui.bottom(), " Nothing to undo.");
}

#[test]
fn the_offer_goes_with_the_account() {
    let mut ui = moved();
    let account = JiraAccount {
        site: "other.example".into(),
        email: "alex@shop.example".into(),
        board: 7,
    };
    let data = Snapshot {
        account: Some(account),
        ..snapshot()
    };

    ui.app.on_message(ToUi::Snapshot(Box::new(data)));

    assert!(!ui.shows("Undo:"), "{}", ui.bottom());
    assert_eq!(ui.keys("u"), []);
}

/// The key would do nothing there, or something else.
#[test]
fn the_offer_is_only_shown_where_its_key_works() {
    let mut ui = moved();
    ui.key(ENTER);
    ui.app.on_message(can_undo(1, WHAT));
    assert!(!ui.shows("Undo:"), "the key has closed the message");

    let mut ui = moving();
    ui.keys("?");
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(told(1, DONE));
    assert_eq!(ui.bottom(), format!(" {DONE}"));

    let mut open = Running::open("$ ", (80, 24));
    open.ui.app.on_message(can_undo(1, WHAT));
    open.ui.right_click("$");
    assert!(!open.ui.shows("Undo:"), "{}", open.ui.text());
}

/// Then the key is about that story.
#[test]
fn a_story_by_an_ai_hides_the_offer() {
    let mut ui = open(":board", snapshot());
    let (ask, _) = asked(&ui.command(":ai pay by invoice"));
    ui.app.on_message(can_undo(1, WHAT));
    let made = AiStory {
        id: uuid::Uuid::from_u128(1),
        key: StoryKey("PAY-201".into()),
    };
    let result = AiResult {
        made: vec![made],
        text: "Created PAY-201.".into(),
        is_ok: true,
        unsaved: Vec::new(),
    };
    answer(&mut ui, ask, StoryAnswer::AiEnded(result));

    ui.right_click("PAY-155");

    assert!(!ui.shows("Undo:"), "{}", ui.text());
    ui.key(ESC);
    assert!(matches!(
        ui.keys("u")[..],
        [Effect::Send(ToEngine::NewStory { .. })]
    ));
}

#[test]
fn a_long_message_leaves_room_for_the_offer() {
    let mut ui = moving();
    ui.size = (80, 24);
    let names = "PAY-160, PAY-161, PAY-162";
    ui.app
        .on_message(can_undo(1, &format!("{names} to {}", "Sprint ".repeat(20))));
    let why = "PAY-163: It is locked, and nobody knows why that is so.";
    ui.app.on_message(failed(1, why));

    // Both have a row, and nothing of the reason is missing.
    let [above, text] = [22, 23].map(|row| ui.lines()[row].clone());
    assert_eq!(above, format!(" {why}"));
    assert!(text.starts_with(&format!(" u Undo: {names} to")), "{text}");
    // It has the whole row then, not only half of it.
    assert!((70..=79).contains(&text.chars().count()), "{text}");

    let effects = ui.click("u Undo");
    assert_eq!(effects, [act(2, undo(), false)]);
}

#[test]
fn strange_characters_in_an_offer_are_cleaned() {
    let mut ui = moving();
    ui.app
        .on_message(can_undo(1, "PAY-158 to \u{1b}[2J\u{202e}Done\n"));
    ui.app.on_message(told(1, "Moved."));

    assert!(ui.bottom().contains("Undo: PAY-158 to"), "{}", ui.bottom());
    assert!(!ui.text().contains(['\u{1b}', '\u{202e}']));
}

/// In the question of an undo, the same key skips it and takes back an older one.
#[test]
fn the_question_of_an_undo_hides_the_offer() {
    let mut ui = moved();
    assert_eq!(ui.keys("u"), [act(2, undo(), false)]);
    ui.click("PAY-157");
    assert_eq!(ui.keys("L").len(), 1);
    let ways = ActionOutcome::Choose {
        question: "Which way?".into(),
        options: vec![Choice {
            via: "31".into(),
            label: "Reopen".into(),
        }],
    };
    ui.app.on_message(outcome(2, ways));

    let what = "PAY-157 to In Progress";
    ui.app.on_message(can_undo(3, what));
    ui.app.on_message(told(3, "Moved PAY-157 to In Progress."));

    assert!(ui.shows("u Skip"), "{}", ui.text());
    assert_eq!(ui.bottom(), " Moved PAY-157 to In Progress.");
}

/// Neither the key nor a click would reach it.
#[test]
fn an_open_list_hides_the_offer() {
    let mut ui = moving();
    ui.right_click("PAY-155");
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(told(1, DONE));

    assert!(ui.shows("Card right ("), "{}", ui.text());
    assert_eq!(ui.bottom(), format!(" {DONE}"));
    assert!(!ui.shows("Undo:"), "the list is older: {}", ui.text());
}

/// The engine has not said that it can be undone.
#[test]
fn a_change_without_an_offer_shows_no_undo() {
    let mut ui = moving();
    ui.app.on_message(told(1, DONE));
    assert_eq!(ui.bottom(), format!(" {DONE}"));

    ui.right_click("PAY-155");

    assert!(ui.shows("Card right ("), "{}", ui.text());
    assert!(!ui.shows("Undo"), "{}", ui.text());
}

/// The second click was not meant for the change before it.
#[test]
fn a_double_click_does_not_undo_the_next_offer() {
    let mut ui = moving();
    ui.click("PAY-157");
    assert_eq!(ui.keys("L").len(), 1);
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(told(1, DONE));
    let place = ui.place_of("Undo: PAY-158");
    let first = ui.blind_mouse(LEFT, place, 60_000);
    assert_eq!(first, [act(3, undo(), false)]);

    let next = UndoOffer {
        change: CHANGE + 1,
        request: 2,
        what: "PAY-157 to In Progress".into(),
    };
    ui.app.on_message(ToUi::CanUndo(Some(next)));
    ui.app.on_message(told(2, "Moved PAY-157 to In Progress."));
    assert_eq!(ui.place_of("Undo: PAY-157"), place);

    assert_eq!(ui.blind_mouse(LEFT, place, 60_300), []);
    let too_soon = " The second click came too soon, so it did nothing.";
    assert_eq!(ui.bottom(), too_soon);
}

#[test]
fn an_undo_without_a_key_can_still_be_clicked() {
    let unbound = [("undo".to_string(), Vec::new())].into();
    let keymap = KeyMap::with(&unbound).expect("valid keys");
    let mut ui = Ui::with(App::new(keymap));
    ui.app.on_message(same_version());
    show(&mut ui, snapshot());
    ui.command(":board");
    ui.keys("L");
    ui.app.on_message(can_undo(1, WHAT));
    ui.app.on_message(told(1, "Moved."));
    assert_eq!(ui.bottom(), " Moved.   Undo: PAY-158 to In Progress");

    assert_eq!(ui.click("Undo:"), [act(2, undo(), false)]);
}

#[test]
fn the_offer_looks_right() {
    let mut ui = moved();
    ui.size = (80, 24);
    insta::assert_snapshot!("undo_message_80x24", ui.text());
    ui.right_click("PAY-155");
    insta::assert_snapshot!("undo_list_80x24", ui.text());
}
