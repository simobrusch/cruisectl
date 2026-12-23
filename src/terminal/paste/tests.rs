use super::*;

const MARKS: Modes = Modes {
    paste_marks: true,
    ..PLAIN
};
const PLAIN: Modes = Modes {
    application_cursor: false,
    application_keypad: false,
    new_line: false,
    paste_marks: false,
    focus: false,
    alternate_screen: false,
    wheel_as_arrows: false,
    mouse: crate::terminal::MouseEvents::None,
    mouse_format: crate::terminal::MouseFormat::Bytes,
    keyboard: 0,
};

fn ready(text: &str) -> Paste {
    Paste::Ready(text.as_bytes().to_vec())
}

fn ask(text: &str, shown: &str) -> Paste {
    Paste::AskFirst {
        bytes: text.as_bytes().to_vec(),
        shown: shown.to_owned(),
    }
}

#[test]
fn the_user_sees_hidden_signs_before_they_are_sent() {
    let text = "ls \u{202e}a\u{200b} ❤️";
    let shown = "ls <U+202E>a<U+200B> ❤️";

    assert_eq!(encode_paste(text, PLAIN), ask(text, shown));
    let marked = format!("\x1b[200~{text}\x1b[201~");
    assert_eq!(encode_paste(text, MARKS), ask(&marked, shown));
    assert_eq!(encode_paste("👩\u{200d}👧", PLAIN), ready("👩\u{200d}👧"));
}

#[test]
fn one_line_goes_through() {
    assert_eq!(encode_paste("ls\t-l ä", PLAIN), ready("ls\t-l ä"));
    assert_eq!(encode_paste("", MARKS), ready(""));
}

#[test]
fn marks_are_added_only_if_asked_for() {
    assert_eq!(encode_paste("a\nb", MARKS), ready("\x1b[200~a\rb\x1b[201~"));
}

#[test]
fn a_text_cannot_end_the_paste_itself() {
    let text = "a\x1b[201~\nreboot\n\u{9b}201~";

    let expected = "\x1b[200~a[201~\rreboot\r201~\x1b[201~";
    assert_eq!(encode_paste(text, MARKS), ready(expected));
}

#[test]
fn without_marks_the_user_is_asked_before_a_line_runs() {
    for text in ["a\nb", "a\r\nb", "a\rb"] {
        assert_eq!(encode_paste(text, PLAIN), ask("a\rb", "a\nb"));
    }
    assert_eq!(encode_paste("a\n", PLAIN), ask("a\r", "a\n"));
}

#[test]
fn control_characters_go() {
    assert_eq!(
        encode_paste("a\x00\x03\x04\x1a\x7f\u{85}b", PLAIN),
        ready("ab")
    );
}

#[test]
fn half_a_text_is_never_sent() {
    let longest = "x".repeat(MAX_PASTE);

    assert_eq!(encode_paste(&longest, PLAIN), ready(&longest));
    assert_eq!(encode_paste(&(longest + "x"), PLAIN), Paste::TooLong);
}
