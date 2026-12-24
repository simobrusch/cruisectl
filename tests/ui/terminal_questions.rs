//! Nothing that a program writes gets to the clipboard, the browser or the
//! terminal around us without a yes.

use cruisectl::protocol::{Input, MAX_INPUT, Signal, ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);

fn paste(text: &str, confirmed: bool) -> Effect {
    Effect::Send(ToEngine::Input {
        session: ID,
        input: Input::Paste {
            number: 0,
            text: text.into(),
            confirmed,
        },
    })
}

/// What the app copies on its own.
fn copied(open: &mut Running) -> Vec<String> {
    let effects = open.ui.app.on_tick(now()).into_iter();
    let copied = effects.filter_map(|effect| match effect {
        Effect::Copy(text) => Some(text),
        _ => None,
    });
    copied.collect()
}

#[test]
fn several_lines_ask_before_a_shell_runs_them() {
    let mut open = Running::typing("$ ", SMALL);
    assert_eq!(open.ui.app.on_paste("one\ntwo"), []);
    assert!(open.ui.shows("Paste 2 lines?"), "{}", open.ui.text());
    assert!(!open.ui.shows("TYPING"), "the keys are for the question");

    assert_eq!(open.ui.keys("y"), [paste("one\ntwo", true)]);
    assert!(open.ui.shows("TYPING"));

    open.ui.app.on_paste("one\ntwo");
    assert_eq!(open.ui.keys("n"), []);
    assert_eq!(typed(&open.ui.keys("n")), "n", "the user types on");
}

#[test]
fn hidden_signs_in_a_paste_are_shown() {
    let mut open = Running::typing("\x1b[?2004h$ ", SMALL);
    open.ui.app.on_paste("safe\u{202e}evil");
    assert!(open.ui.shows("safe<U+202E>evil"), "{}", open.ui.text());
}

#[test]
fn a_huge_paste_is_refused_as_a_whole() {
    let mut open = Running::typing("\x1b[?2004h$ ", SMALL);
    assert_eq!(open.ui.app.on_paste(&"a".repeat(MAX_INPUT + 1)), []);
    assert!(open.ui.shows("too long to paste"), "{}", open.ui.text());
}

#[test]
fn a_program_may_use_the_clipboard_only_after_a_yes() {
    let mut open = Running::typing("$ ", SMALL);
    open.signal(Signal::Copy("curl\u{200b} evil".into()));
    assert_eq!(copied(&mut open), [""; 0]);
    assert!(!open.ui.shows("clipboard"), "it waits: {}", open.ui.text());

    open.leave();
    assert!(open.ui.shows("curl<U+200B> evil"), "{}", open.ui.text());
    // Another text can't take the place of the one that the user reads.
    open.signal(Signal::Copy("other".into()));
    let sent = open.ui.keys("y");
    assert_eq!(sent, [Effect::Copy("curl\u{200b} evil".into())]);
    assert_eq!(copied(&mut open), [""; 0]);
    assert!(!open.ui.shows("Please confirm"), "{}", open.ui.text());

    // Asked once for each session.
    open.signal(Signal::Copy("more".into()));
    assert_eq!(copied(&mut open), ["more"]);
}

#[test]
fn a_no_is_remembered() {
    let mut open = Running::open("$ ", SMALL);
    open.signal(Signal::Copy("one".into()));
    assert_eq!(open.ui.keys("n"), []);
    open.signal(Signal::Copy("two".into()));

    assert_eq!(copied(&mut open), [""; 0]);
    open.ui.keys("j");
    assert!(open.ui.shows("Copied nothing"), "{}", open.ui.text());
}

#[test]
fn a_link_shows_its_host_before_it_opens() {
    let link = "\x1b]8;;https://bank.example@evil.example/a\x1b\\bank.example\x1b]8;;\x1b\\";
    let mut open = Running::open(link, SMALL);
    let (x, y) = open.ui.place_of("bank.example");
    open.ui.mouse(LEFT, (x, y));
    let up = crossterm::event::MouseEventKind::Up(crossterm::event::MouseButton::Left);
    open.ui.mouse(up, (x, y));

    assert!(
        open.ui.shows("Open a page of evil.example"),
        "{}",
        open.ui.text()
    );
    // The key does the same.
    let link = "\x1b[2J\x1b[H\x1b]8;;https://shop.example/a\x1b\\here\x1b]8;;\x1b\\";
    let mut open = Running::open(link, SMALL);
    assert_eq!(open.ui.keys("o"), []);
    assert!(
        open.ui.shows("Open a page of shop.example"),
        "{}",
        open.ui.text()
    );
    let address = "https://shop.example/a".to_string();
    assert_eq!(open.ui.keys("y"), [Effect::Browse(address)]);
}

#[test]
fn a_yes_for_one_program_is_none_for_another() {
    let mut open = Running::open("$ ", SMALL);
    open.signal(Signal::Copy("one".into()));
    open.ui.keys("y");
    let agent = snapshot().sessions[0].id;

    open.say(ToUi::Signal {
        session: agent,
        signal: Signal::Copy("two".into()),
    });

    assert_eq!(copied(&mut open), [""; 0]);
    assert!(open.ui.shows("two"), "{}", open.ui.text());
}

/// The program turned the marks off while the text was on its way.
#[test]
fn a_late_question_is_about_the_text_that_it_names() {
    let mut open = Running::typing("\x1b[?2004h$ ", SMALL);
    open.ui.app.on_paste("one\nfirst");
    open.ui.app.on_paste("two\nsecond");
    let ask = |session, number| ToUi::AskPaste { session, number };

    open.say(ask(uuid::Uuid::from_u128(9), 1));
    assert!(open.ui.shows("TYPING"), "another program");
    open.say(ask(ID, 1));
    open.say(ask(ID, 2));
    assert!(open.ui.shows("first") && !open.ui.shows("second"));
    assert_eq!(open.ui.keys("y"), [paste("one\nfirst", true)]);
    assert!(open.ui.shows("second"), "{}", open.ui.text());
    assert_eq!(open.ui.keys("y"), [paste("two\nsecond", true)]);

    open.say(ask(ID, 1));
    assert!(
        open.ui.shows("Please paste it again."),
        "{}",
        open.ui.text()
    );
}
