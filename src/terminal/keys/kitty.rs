//! The [keyboard protocol of Kitty](https://sw.kovidgoyal.net/kitty/keyboard-protocol/),
//! which can tell all keys apart.

use super::{Form, Held, Key, KeyName, Press, form, legacy};
use crate::terminal::view::Modes;

/// Keys that would look like others get a form of their own.
const DISTINCT: u8 = 1;
/// Repeats and releases are told too.
const PRESSES: u8 = 1 << 1;
/// Also what the key gives with Shift.
const ALTERNATES: u8 = 1 << 2;
/// No key comes as plain text any more.
const ALL: u8 = 1 << 3;
/// Also the text that the key types.
const TEXT: u8 = 1 << 4;

pub(super) fn encode(key: Key, modes: Modes) -> Vec<u8> {
    let has = |flag| modes.keyboard & flag != 0;
    let is_simple = matches!(key.name, KeyName::Enter | KeyName::Tab | KeyName::Backspace);
    if key.press == Press::Up && (!has(PRESSES) || (is_simple && !has(ALL))) {
        return Vec::new();
    }
    if key.press != Press::Up && !has(ALL) && stays_old(key, has(DISTINCT), has(PRESSES)) {
        return legacy::encode(key, modes);
    }
    let held = held(key, has(PRESSES));
    match form(key.name) {
        // The old form of F3 is also an answer about the cursor.
        Some(Form::Letter('R')) => with_number(13, &held, '~'),
        Some(Form::Letter(letter)) if held.is_empty() => format!("\x1b[{letter}"),
        Some(Form::Letter(letter)) => format!("\x1b[1;{held}{letter}"),
        Some(Form::Number(number)) => with_number(number.into(), &held, '~'),
        None => with_text(key, &held, has(ALTERNATES), has(ALL) && has(TEXT)),
    }
    .into_bytes()
}

/// Whether a key that goes down has the same form as without the protocol.
fn stays_old(key: Key, distinct: bool, presses: bool) -> bool {
    let is_told_repeat = presses && key.press == Press::Repeat;
    match key.name {
        KeyName::Character(_) => !distinct || key.held.types_text(),
        KeyName::Enter | KeyName::Tab | KeyName::Backspace => !distinct || key.held.is_empty(),
        _ => !distinct && !is_told_repeat,
    }
}

/// The keys held, and whether this is a repeat or a release.
fn held(key: Key, presses: bool) -> String {
    let held = key.held.0 + 1;
    match key.press {
        Press::Repeat if presses => format!("{held}:2"),
        Press::Up => format!("{held}:3"),
        _ if held > 1 => held.to_string(),
        _ => String::new(),
    }
}

fn with_number(number: u32, held: &str, end: char) -> String {
    let between = if held.is_empty() { "" } else { ";" };
    format!("\x1b[{number}{between}{held}{end}")
}

fn with_text(key: Key, held: &str, alternates: bool, text: bool) -> String {
    let (number, shifted) = number(key);
    let shifted = shifted.filter(|_| alternates && key.held.has(Held::SHIFT));
    let number = match shifted {
        Some(shifted) => format!("{number}:{shifted}"),
        None => number.to_string(),
    };
    let typed = match key.name {
        KeyName::Character(typed) if key.held.types_text() && key.press != Press::Up => Some(typed),
        _ => None,
    };
    match typed.filter(|_| text) {
        Some(typed) => format!("\x1b[{number};{held};{}u", u32::from(typed)),
        None if held.is_empty() => format!("\x1b[{number}u"),
        None => format!("\x1b[{number};{held}u"),
    }
}

/// The number of a key without Shift, and the one with it if that is another.
fn number(key: Key) -> (u32, Option<u32>) {
    if let Some(number) = keypad(key) {
        return (number, None);
    }
    match key.name {
        KeyName::Character(typed) => {
            let mut small = typed.to_lowercase();
            let small = small
                .next()
                .filter(|_| small.next().is_none())
                .unwrap_or(typed);
            let shifted = (small != typed).then_some(u32::from(typed));
            (small.into(), shifted)
        }
        KeyName::Tab => (9, None),
        KeyName::Enter => (13, None),
        KeyName::Escape => (27, None),
        KeyName::Backspace => (127, None),
        KeyName::Function(number) => (57_363 + u32::from(number), None),
        _ => (0, None),
    }
}

fn keypad(key: Key) -> Option<u32> {
    let index = match key.name {
        KeyName::Character(digit) if digit.is_ascii_digit() => u32::from(digit) - u32::from('0'),
        KeyName::Character('.') => 10,
        KeyName::Character('/') => 11,
        KeyName::Character('*') => 12,
        KeyName::Character('-') => 13,
        KeyName::Character('+') => 14,
        KeyName::Enter => 15,
        KeyName::Character('=') => 16,
        _ => return None,
    };
    key.keypad.then_some(57_399 + index)
}
