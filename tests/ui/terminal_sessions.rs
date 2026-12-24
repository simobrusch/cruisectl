//! What becomes of an open terminal when the engine, the window or the program
//! changes.

use crossterm::event::{MouseButton, MouseEventKind};
use cruisectl::domain::{How, SessionState, Snapshot};
use cruisectl::protocol::{Input, ToEngine, ToUi};
use cruisectl::terminal::{Colors, Rgb, Screen, View};
use cruisectl::ui::app::{Effect, Outer};

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);
const LARGE: (u16, u16) = (160, 45);

/// As a new engine tells it: it knows the shell of the old one.
fn after_a_restart() -> Snapshot {
    let mut snapshot = with_shell();
    snapshot.shells[0].state = SessionState::Ended(How::EngineLost);
    snapshot
}

fn restart(open: &mut Running, snapshot: Snapshot) -> Vec<Effect> {
    open.ui.app.on_disconnect();
    open.say(same_version());
    open.say(ToUi::Snapshot(Box::new(snapshot)));
    open.ui.buffer();
    open.ui.app.on_tick(now())
}

#[test]
fn a_shell_of_an_old_engine_takes_no_keys() {
    let mut open = Running::typing("$ last words", SMALL);
    restart(&mut open, after_a_restart());

    assert!(open.ui.shows("ENDED"), "{}", open.ui.text());
    assert!(!open.ui.shows("TYPING") && open.ui.shows("last words"));
    assert_eq!(open.ui.keys("x"), []);
    assert!(open.ui.shows("Press Esc to go back."), "{}", open.ui.text());
}

#[test]
fn a_terminal_that_cannot_open_again_has_ended() {
    let mut open = Running::typing("$ last words", SMALL);
    restart(&mut open, with_shell());
    open.say(ToUi::Refused {
        session: ID,
        why: "This session is not there any more.".into(),
    });

    assert!(open.ui.shows("ENDED"), "{}", open.ui.text());
    assert!(open.ui.shows("last words"));
}

#[test]
fn a_refused_input_closes_nothing() {
    let mut open = Running::typing("$ here", SMALL);
    open.say(ToUi::Refused {
        session: ID,
        why: "The program isn't reading.".into(),
    });
    assert!(open.ui.shows("TYPING") && open.ui.shows("here"));
    assert!(open.ui.shows("isn't reading"), "{}", open.ui.text());
    assert_eq!(typed(&open.ui.keys("a")), "a");
}

#[test]
fn a_new_size_shows_the_newest_lines_and_says_so() {
    let mut open = Running::open("", SMALL);
    let lines: String = (1..=99).map(|n| format!("row {n}\n")).collect();
    open.write(&lines);
    open.ui.keys("gg");
    open.load();
    assert!(open.ui.shows("row 1\n"), "{}", open.ui.text());

    open.ui.size = LARGE;
    open.ui.buffer();
    open.ui.app.on_tick(now());

    assert!(!open.ui.shows("row 1\n"), "{}", open.ui.text());
    assert!(
        open.ui.shows("The window has another size"),
        "{}",
        open.ui.text()
    );
}

/// Only when the user reads, or it would be noise.
#[test]
fn a_new_size_of_a_live_terminal_needs_no_words() {
    let mut open = Running::open("$ ", SMALL);
    open.ui.size = LARGE;
    open.ui.buffer();
    open.ui.app.on_tick(now());
    assert!(!open.ui.shows("The window has another size"));
}

#[test]
fn a_whole_view_takes_the_place_of_the_old_one() {
    let mut open = Running::typing("old text\nsecond line", SMALL);
    let mut screen = Screen::new(room(SMALL), 100);
    screen.feed(b"new");
    let changes = screen.view().changes_since(&View::default());
    open.say(ToUi::View {
        session: ID,
        whole: true,
        changes: Box::new(changes),
    });
    assert!(open.ui.shows("new"), "{}", open.ui.text());
    assert!(!open.ui.shows("second line"), "{}", open.ui.text());
}

#[test]
fn a_drag_goes_on_outside_of_the_terminal() {
    let mut open = Running::open("one\ntwo", SMALL);
    let (x, y) = open.ui.place_of("one");
    open.ui.mouse(LEFT, (x, y));
    let drag = MouseEventKind::Drag(MouseButton::Left);
    open.ui.mouse(drag, (x + 3, y + 1));
    open.ui.mouse(drag, (0, 0));
    open.ui.mouse(MouseEventKind::Up(MouseButton::Left), (0, 0));
    // The end didn't get lost: the next move selects nothing.
    open.ui.mouse(drag, (x + 3, y + 1));

    assert_eq!(open.ui.keys("y"), [Effect::Copy("o".into())]);
}

fn focus(effects: &[Effect]) -> Vec<bool> {
    let one = |effect: &Effect| match effect {
        Effect::Send(ToEngine::Input {
            input: Input::Focus(has_focus),
            ..
        }) => Some(*has_focus),
        _ => None,
    };
    effects.iter().filter_map(one).collect()
}

#[test]
fn the_program_hears_when_the_window_loses_the_focus() {
    let mut open = Running::typing("$ ", SMALL);
    assert_eq!(focus(&open.ui.app.on_tick(now())), [true]);
    open.ui.app.on_focus(false);
    assert_eq!(focus(&open.ui.app.on_tick(now())), [false]);
    open.ui.app.on_focus(true);
    assert_eq!(focus(&open.ui.app.on_tick(now())), [true]);
}

#[test]
fn a_new_connection_hears_the_colors_again() {
    let mut open = Running::typing("$ ", SMALL);
    let colors = Colors {
        background: Some(Rgb(1, 2, 3)),
        ..Colors::default()
    };
    let app = std::mem::replace(&mut open.ui, Ui::fresh()).app;
    open.ui.app = app.with_outer(Outer {
        colors: colors.clone(),
        ..Outer::default()
    });
    let told = Effect::Send(ToEngine::Colors(colors));
    let first = restart(&mut open, with_shell());
    assert_eq!(first[0], told);
    let second = restart(&mut open, with_shell());
    assert_eq!(second[0], told);
}
