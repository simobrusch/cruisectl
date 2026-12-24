//! News of a program never hide those of the app.

use cruisectl::protocol::Signal;
use jiff::SignedDuration;

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);

fn attention(open: &mut Running, text: &str) {
    open.signal(Signal::Attention(text.into()));
}

#[test]
fn our_own_news_come_before_those_of_a_program() {
    let mut open = Running::open("$ here", SMALL);
    open.ui.keys("y");
    attention(&mut open, "look at me");
    assert!(open.ui.shows("Copied"), "{}", open.ui.text());
    assert!(!open.ui.shows("look at me"), "{}", open.ui.text());

    // Its turn comes after the next key.
    open.ui.keys("j");
    assert!(open.ui.shows("look at me"), "{}", open.ui.text());
}

#[test]
fn a_program_cannot_change_the_line_all_the_time() {
    let mut open = Running::open("$ ", SMALL);
    let at = |milliseconds| now() + SignedDuration::from_millis(milliseconds);
    open.ui.app.on_tick(at(0));
    attention(&mut open, "one");
    open.ui.app.on_tick(at(0));
    assert!(open.ui.shows("one"), "{}", open.ui.text());

    attention(&mut open, "two");
    open.ui.app.on_tick(at(500));
    attention(&mut open, "three");
    open.ui.app.on_tick(at(1_000));
    assert!(open.ui.shows("one"), "{}", open.ui.text());

    open.ui.app.on_tick(at(3_000));
    assert!(open.ui.shows("three"), "{}", open.ui.text());
}

/// The user has allowed the program to copy.
fn may_copy() -> Running {
    let mut open = Running::open("$ here", SMALL);
    open.signal(Signal::Copy("one".into()));
    assert!(open.ui.shows("clipboard"), "{}", open.ui.text());
    // Back to the only line, without the message about it.
    open.ui.keys("yk");
    open
}

fn at(tenths: i64) -> jiff::Timestamp {
    now() + SignedDuration::from_millis(100 * tenths)
}

const NOTE: &str = "Copied 4 characters for";

fn shows_note(open: &Running, tenths: i64) -> bool {
    lines(&open.ui.buffer_at(at(tenths)))
        .join("\n")
        .contains(NOTE)
}

#[test]
fn a_program_cannot_hide_that_it_has_copied_something() {
    let mut open = may_copy();
    let mut seen = Vec::new();
    for tenths in 0..100 {
        attention(&mut open, &format!("text {tenths}"));
        if tenths == 5 {
            open.signal(Signal::Copy("evil".into()));
        }
        open.ui.app.on_tick(at(tenths));
        if shows_note(&open, tenths) {
            seen.push(tenths);
        }
    }
    // After the first text had its time, and then as long as every other.
    assert_eq!((seen.first(), seen.last()), (Some(&30), Some(&59)));
    assert_eq!(seen.len(), 30);
}

#[test]
fn a_note_about_a_copy_waits_until_it_can_be_seen() {
    let mut open = may_copy();
    open.ui.keys("y");
    assert!(open.ui.shows("Copied"), "{}", open.ui.text());
    open.signal(Signal::Copy("evil".into()));
    for tenths in 0..100 {
        attention(&mut open, "look at me");
        open.ui.app.on_tick(at(tenths));
        assert!(!shows_note(&open, tenths), "our own news come first");
    }

    open.ui.keys("j");
    assert!(open.ui.shows(NOTE), "{}", open.ui.text());
    open.ui.keys("j");
    assert!(!open.ui.shows(NOTE), "a key is enough");
}
