//! Typing into several chosen sessions at once.

use cruisectl::domain::{How, SessionState};
use cruisectl::protocol::{Input, ToEngine, ToUi};
use uuid::Uuid;

use super::split_support::*;
use super::support::*;

const BADGE: &str = "TYPING IN 2 SESSIONS";

/// Three shells, of which the first two are chosen. The second one has the
/// focus.
fn chosen() -> Split {
    let mut split = Split::columns(LARGE, &["alpha", "bravo", "coral"]);
    split.window("hahal");
    split.told();
    split
}

fn together() -> Split {
    let mut split = chosen();
    split.window("b");
    split
}

/// What was pasted, and into which shells.
fn pasted(split: &mut Split) -> Vec<(Uuid, String, bool)> {
    let told = split.told().into_iter();
    told.filter_map(|message| match message {
        ToEngine::Input {
            session,
            input: Input::Paste {
                text, confirmed, ..
            },
        } => Some((session, text, confirmed)),
        _ => None,
    })
    .collect()
}

fn paste(split: &mut Split, text: &str) {
    split.ui.buffer();
    let effects = split.ui.app.on_paste(text);
    split.take(effects);
}

#[test]
fn choosing_alone_sends_nothing_elsewhere() {
    let mut split = chosen();
    assert_eq!(split.ui.places_of("CHOSEN").len(), 2, "{}", split.ui.text());
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
    assert!(!split.ui.shows(BADGE));
}

#[test]
fn once_it_is_on_all_chosen_ones_get_the_keys() {
    let mut split = together();
    assert!(
        split.ui.shows("Keys will go to 2 sessions"),
        "{}",
        split.ui.text()
    );
    split.keys("ils");
    split.key(ENTER);
    let text = "ls<Enter>";
    assert_eq!(split.typed(), text_of(&[("alpha", text), ("bravo", text)]));
    assert_eq!(split.ui.places_of(BADGE).len(), 1, "{}", split.ui.text());
    assert_eq!(split.ui.places_of("TYPING TOO").len(), 1);

    // The way out ends it for all.
    split.ctrl('q');
    split.keys("j");
    assert_eq!(split.typed(), text_of(&[]));
    assert!(!split.ui.shows("TYPING TOO"));
    split.window("b");
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
}

#[test]
fn the_way_out_twice_goes_to_all() {
    let mut split = together();
    split.keys("i");
    let press = |split: &mut Split, at| {
        let event = super::terminal_support::ctrl('q');
        let at = now() + jiff::SignedDuration::from_millis(at);
        let effects = split.ui.app.on_key(event, at);
        split.take(effects);
    };
    press(&mut split, 2_000);
    press(&mut split, 2_300);
    assert_eq!(split.typed(), text_of(&[("alpha", "^q"), ("bravo", "^q")]));
}

/// Nobody expects that keys in another pane go elsewhere as well.
#[test]
fn a_pane_that_is_not_chosen_types_alone() {
    let mut split = together();
    split.window("l");
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("coral", "x")]));
    assert!(!split.ui.shows(BADGE) && !split.ui.shows("TYPING TOO"));
}

#[test]
fn it_needs_two_chosen_panes() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("b");
    assert!(
        split
            .ui
            .shows("Choose at least two panes first, with Ctrl+w a."),
        "{}",
        split.ui.text()
    );
    split.window("aab");
    assert!(split.ui.shows("Choose at least two panes first"));
}

#[test]
fn another_tab_turns_it_off() {
    let mut split = together();
    split.window("tn");
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
    assert!(!split.ui.shows("CHOSEN"));
}

/// Keys must not go where the user can't see them.
#[test]
fn it_ends_when_a_chosen_pane_is_out_of_view() {
    let mut split = together();
    split.window("z");
    assert!(
        split.ui.shows("Typing together is off"),
        "{}",
        split.ui.text()
    );
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));

    let mut split = together();
    split.keys("i");
    split.ui.size = SMALL;
    split.tick();
    split.keys("x");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));

    let mut split = together();
    split.keys("i");
    let mut data = with_shells(6);
    data.shells[0].state = SessionState::Ended(How::Stopped);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.ui.app.on_message(ToUi::SessionEnded {
        session: id("alpha"),
    });
    split.tick();
    split.keys("x");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
}

#[test]
fn the_end_of_the_engine_turns_it_off() {
    let mut split = together();
    split.keys("i");
    split.ui.app.on_disconnect();
    split.ui.app.on_message(same_version());
    split
        .ui
        .app
        .on_message(ToUi::Snapshot(Box::new(with_shells(6))));
    split.tick();
    split.keys("x");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
}

#[test]
fn a_paste_that_could_run_something_asks_once_and_names_all() {
    let mut split = together();
    split.keys("i");
    paste(&mut split, "rm notes.txt\nls\n");
    assert_eq!(pasted(&mut split), []);
    let text = split.ui.text();
    assert!(text.contains("Paste 2 lines into 2 sessions?"), "{text}");
    assert!(text.contains("- shell in alpha") && text.contains("- shell in bravo"));
    assert!(!text.contains("- shell in coral"));

    split.keys("y");
    let all = |split: &mut Split| {
        let mut all = pasted(split);
        all.sort_unstable();
        all
    };
    let text = "rm notes.txt\nls\n".to_string();
    let expected = [
        (id("alpha"), text.clone(), true),
        (id("bravo"), text.clone(), true),
    ];
    assert_eq!(all(&mut split), expected);

    paste(&mut split, &text);
    split.keys("n");
    assert_eq!(pasted(&mut split), []);

    // A harmless one goes to all at once.
    paste(&mut split, "word");
    let targets: Vec<_> = all(&mut split).into_iter().map(|(id, ..)| id).collect();
    assert_eq!(targets, [id("alpha"), id("bravo")]);
}

/// One program takes a paste as a whole, the other one would run each line.
#[test]
fn one_careful_program_is_enough_for_a_question() {
    let mut split = together();
    split.write("bravo", "\x1b[?2004h");
    split.keys("i");
    paste(&mut split, "one\ntwo\n");
    assert_eq!(pasted(&mut split), []);
    split.keys("y");
    assert_eq!(pasted(&mut split).len(), 2);
}

/// The programs changed what they want while the text was on its way.
#[test]
fn the_question_of_the_engine_comes_once_for_all() {
    let mut split = together();
    split.write("alpha", "\x1b[?2004h");
    split.write("bravo", "\x1b[?2004h");
    split.keys("i");
    split.ui.buffer();
    let effects = split.ui.app.on_paste("one\ntwo\n");
    for effect in &effects {
        if let cruisectl::ui::app::Effect::Send(ToEngine::Input {
            session,
            input: Input::Paste { number, .. },
        }) = effect
        {
            split.ui.app.on_message(ToUi::AskPaste {
                session: *session,
                number: *number,
            });
        }
    }
    let text = split.ui.text();
    assert!(text.contains("Paste 2 lines into 2 sessions?"), "{text}");
    split.told();
    split.keys("y");
    assert_eq!(pasted(&mut split).len(), 2);
    assert!(split.ui.shows(BADGE), "{}", split.ui.text());
}

#[test]
fn a_list_or_a_story_can_not_be_chosen() {
    let mut split = Split::new(LARGE);
    split.window("a");
    assert!(split.ui.shows("Only a session or a shell can be chosen."));
}

#[test]
fn it_does_not_begin_as_long_as_one_is_out_of_view() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("ahaz");
    split.window("b");
    assert!(split.ui.shows("is out of view."), "{}", split.ui.text());
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("alpha", "x")]));
}

#[test]
fn typing_together_says_when_it_begins() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("ahalb");
    let text = "Keys will go to 2 sessions once you type in one of them.";
    assert!(split.ui.shows(text), "{}", split.ui.text());
}

#[test]
fn closing_a_pane_says_that_its_session_runs_on() {
    let mut split = together();
    split.window("q");
    let text = split.ui.text();
    let off = "Typing together is off, as the pane of shell in bravo is closed.";
    assert!(text.contains(off), "{text}");
    assert!(text.contains("The session runs on."), "{text}");

    // The list has taken its place.
    let mut split = together();
    split.key(ESC);
    let text = split.ui.text();
    let off = "Typing together is off, as shell in bravo is no longer in a pane.";
    assert!(text.contains(off), "{text}");
    assert!(text.contains("The session runs on."), "{text}");

    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("q");
    let text = split.ui.text();
    assert!(
        text.contains("The pane is closed, but shell in bravo runs on."),
        "{text}"
    );

    // It is still in the other pane, or it has ended.
    let mut split = Split::columns(LARGE, &["alpha", "alpha"]);
    split.window("q");
    assert!(!split.ui.shows("runs on"), "{}", split.ui.text());
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    let mut data = with_shells(6);
    data.shells[1].state = SessionState::Ended(How::Stopped);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.window("q");
    assert!(!split.ui.shows("runs on"), "{}", split.ui.text());
}
