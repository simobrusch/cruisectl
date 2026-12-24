//! The way out of a terminal, and the same keys for the program.

use std::time::Duration;

use crossterm::event::KeyCode;
use cruisectl::protocol::Signal;
use cruisectl::ui::app::Effect;
use cruisectl::ui::pane::way_out::WayOut;

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);

/// Presses `Ctrl+q` this long after the first look.
fn way_out(open: &mut Running, milliseconds: u64) -> Vec<Effect> {
    open.ui.buffer();
    let at = now() + Duration::from_millis(milliseconds);
    open.ui.app.on_key(ctrl('q'), at)
}

#[test]
fn a_late_second_ctrl_q_is_not_for_the_program() {
    let mut open = Running::typing("$ ", SMALL);
    way_out(&mut open, 1_000);
    assert_eq!(way_out(&mut open, 2_100), []);
    assert!(open.ui.shows("NAVIGATION"), "{}", open.ui.text());
    // Nor does it count as a first one.
    assert_eq!(way_out(&mut open, 2_500), []);
    assert!(open.ui.shows("NAVIGATION"));
}

/// What the user does between two presses.
type Step = fn(&mut Running);

#[test]
fn whatever_happens_between_ends_the_wait() {
    let between: [(&str, Step); 4] = [
        ("a click", |open| {
            open.ui.buffer();
            open.ui.blind_mouse(LEFT, (5, 5), 1_200);
        }),
        ("the wheel", |open| {
            let wheel = crossterm::event::MouseEventKind::ScrollUp;
            open.ui.blind_mouse(wheel, (5, 5), 1_200);
        }),
        ("a key", |open| {
            open.ui.blind_key(KeyCode::Char('k'));
        }),
        ("a pasted text", |open| {
            open.ui.app.on_paste("text");
        }),
    ];
    for (what, act) in between {
        let mut open = Running::typing("$ ", SMALL);
        way_out(&mut open, 1_000);
        act(&mut open);
        assert_eq!(way_out(&mut open, 1_400), [], "{what}");
        assert!(open.ui.shows("NAVIGATION"), "{what}: {}", open.ui.text());
    }
}

#[test]
fn the_user_can_choose_the_way_out() {
    let mut open = Running::typing("$ ", SMALL);
    let way_out = WayOut::parse("f12").expect("valid");
    let app = std::mem::replace(&mut open.ui, Ui::fresh()).app;
    open.ui.app = app.with_way_out(way_out);
    // For the terminals that open from now on.
    open.leave();
    open.ui.key(ESC);
    open.ui.key(ENTER);
    open.ui.keys("i");
    open.ui.app.on_tick(now());
    assert!(open.ui.shows("F12 Stop typing"), "{}", open.ui.text());

    assert_eq!(typed(&open.ui.ctrl('q')), "^q");
    assert!(open.ui.shows("TYPING"));
    open.ui.key(KeyCode::F(12));
    assert!(open.ui.shows("NAVIGATION"), "{}", open.ui.text());
    open.ui.keys("i");
    open.ui.ctrl('\\');
    open.ui.ctrl('n');
    assert!(open.ui.shows("NAVIGATION"), "{}", open.ui.text());

    open.ui.keys("i");
    open.signal(Signal::Copy("text".into()));
    let hint = "Something needs your answer. Press F12 to see it.";
    assert!(open.ui.shows(hint), "{}", open.ui.text());
}

/// The same key gives another letter there.
#[test]
fn a_russian_layout_has_the_same_ways_out() {
    for way in [&['й'][..], &['\\', 'т']] {
        let mut open = Running::typing("$ ", SMALL);
        for key in way {
            assert_eq!(open.ui.ctrl(*key), []);
        }
        assert!(open.ui.shows("NAVIGATION"), "{way:?}");
    }
}

/// With Kitty's protocol it doesn't arrive as Esc.
#[test]
fn ctrl_and_a_bracket_is_esc_in_our_own_screens() {
    let mut ui = Ui::real();
    ui.keys("?");
    assert!(ui.shows("All keys") || ui.shows("Keys"), "{}", ui.text());
    let help = ui.text();
    ui.ctrl('[');
    assert_ne!(ui.text(), help);

    ui.keys(":boa");
    ui.ctrl('[');
    assert!(!ui.shows(":boa"), "{}", ui.text());
}
