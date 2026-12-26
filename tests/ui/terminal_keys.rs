//! Keys go to the program or to the app, and the user always sees which.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use cruisectl::protocol::{ActionOutcome, Input, ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);

#[test]
fn while_typing_every_key_goes_to_the_program() {
    let mut open = Running::typing("$ ", SMALL);
    assert!(open.ui.shows("TYPING"), "{}", open.ui.text());

    let mut sent = open.ui.keys(":q?u/ x1");
    for code in [ENTER, ESC, TAB, KeyCode::Up] {
        sent.extend(open.ui.key(code));
    }
    sent.extend(open.ui.ctrl('c'));
    sent.extend(open.ui.ctrl('w'));

    let expected = ":q?u/ x1<Enter><Escape><Tab><Up>^c^w";
    assert_eq!(typed(&sent), expected);
    assert!(open.ui.shows("TYPING"));
}

#[test]
fn both_ways_lead_out_and_the_screen_says_so() {
    for way in [&['q'][..], &['\\', 'n'], &['4', 'n']] {
        let mut open = Running::typing("$ ", SMALL);
        for key in way {
            assert_eq!(open.ui.ctrl(*key), []);
        }
        assert!(open.ui.shows("NAVIGATION"), "{}", open.ui.text());
        assert!(!open.ui.shows("TYPING"));
        assert_eq!(open.ui.keys("j"), []);
    }
}

#[test]
fn a_key_that_may_lead_out_is_shown_until_the_next_one() {
    let mut open = Running::typing("$ ", SMALL);
    open.ui.ctrl('\\');
    assert!(open.ui.bottom().ends_with("Ctrl+\\"), "{}", open.ui.text());

    assert_eq!(typed(&open.ui.keys("a")), "^\\a");
    assert!(!open.ui.shows("Ctrl+\\"));
}

#[test]
fn ctrl_q_twice_sends_it() {
    let mut open = Running::typing("$ ", SMALL);
    let press = |open: &mut Running, after| {
        open.ui.buffer();
        open.ui
            .app
            .on_key(ctrl('q'), now() + Duration::from_millis(after))
    };
    assert_eq!(press(&mut open, 1_000), []);
    assert_eq!(typed(&press(&mut open, 1_300)), "^q");
    assert!(open.ui.shows("TYPING"));
}

#[test]
fn the_way_out_can_be_clicked() {
    let mut open = Running::typing("$ ", SMALL);
    open.ui.click("Stop typing");
    assert!(open.ui.shows("NAVIGATION"), "{}", open.ui.text());
    open.ui.click("Type");
    assert!(open.ui.shows("TYPING"), "{}", open.ui.text());
    // Another screen as well.
    open.ui.click("Board");
    assert!(!open.ui.shows("TYPING"), "{}", open.ui.text());
}

#[test]
fn the_end_of_a_key_follows_its_start() {
    let mut open = Running::typing("$ ", SMALL);
    let up = |code| KeyEvent {
        kind: KeyEventKind::Release,
        ..KeyEvent::from(code)
    };
    open.ui.keys("a");
    open.leave();
    assert_eq!(
        typed(&open.ui.app.on_key(up(KeyCode::Char('a')), now())),
        "a"
    );
    assert_eq!(open.ui.app.on_key(up(KeyCode::Char('j')), now()), []);
}

/// Else what the user types would be an answer.
#[test]
fn a_question_waits_while_the_user_types() {
    let mut open = Running::open("$ ", SMALL);
    open.ui.keys("i");
    let question = ActionOutcome::NeedsConfirmation("Really?".into());
    // An action from before is asked about only now.
    open.leave();
    open.ui.key(ESC);
    open.ui.command(":board");
    let sent = open.ui.keys("L");
    assert_eq!(sent.len(), 1, "{sent:?}");
    open.ui.command(":agents");
    open.ui.key(ENTER);
    open.ui.keys("i");
    open.say(outcome(1, question));

    assert!(!open.ui.shows("Really?"), "{}", open.ui.text());
    assert!(open.ui.shows("Something needs your answer."));
    assert_eq!(open.ui.keys("y").len(), 0, "the program isn't open yet");
    open.leave();
    assert!(open.ui.shows("Really?"), "{}", open.ui.text());
}

/// What is typed ahead must not become commands.
#[test]
fn keys_after_the_end_of_the_program_do_nothing() {
    let mut open = Running::typing("$ exit", SMALL);
    open.say(ToUi::SessionEnded { session: ID });
    assert!(open.ui.shows("ENDED"), "{}", open.ui.text());

    assert_eq!(open.ui.keys("ux:q"), []);
    assert!(open.ui.shows("Press Esc to go back."), "{}", open.ui.text());
    open.ui.key(ESC);
    assert!(open.ui.shows("Running  3"), "{}", open.ui.text());
}

#[test]
fn keys_without_an_engine_do_nothing() {
    let mut open = Running::typing("$ ", SMALL);
    open.ui.app.on_disconnect();
    assert!(open.ui.shows("The engine stopped. Press Esc and then r"));
    assert_eq!(open.ui.keys("r:q"), []);
    open.ui.key(ESC);
    assert!(open.ui.shows("NAVIGATION"));
    assert_eq!(open.ui.keys("r"), [Effect::RestartEngine]);

    let mut open = Running::typing("$ ", SMALL);
    open.ui.app.on_late_engine();
    let late = "The engine wasn't ready in time. Press Esc and then r";
    assert!(open.ui.shows(late), "{}", open.ui.text());
}

#[test]
fn a_paste_reaches_the_program_in_one_piece() {
    let mut open = Running::typing("\x1b[?2004h$ ", SMALL);
    let text = "one\ntwo";
    let sent = open.ui.app.on_paste(text);
    let paste = ToEngine::Input {
        session: ID,
        input: Input::Paste {
            number: 1,
            text: text.into(),
            confirmed: false,
        },
    };
    assert_eq!(sent, [Effect::Send(paste)]);
}

#[test]
fn a_paste_in_navigation_says_what_to_do() {
    let mut open = Running::open("$ ", SMALL);
    assert_eq!(open.ui.app.on_paste("rm"), []);
    assert!(open.ui.shows("Press i to type"), "{}", open.ui.text());
}

#[test]
fn in_a_window_without_room_nothing_is_sent() {
    let mut open = Running::typing("$ ", SMALL);
    open.ui.app.on_tick(now());
    open.ui.size = (70, 20);
    assert_eq!(open.ui.keys("a"), []);
    assert_eq!(open.ui.app.on_tick(now()), [], "and the size stays");
}
