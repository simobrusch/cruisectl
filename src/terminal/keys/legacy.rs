//! The bytes that terminals have always sent, in the form of xterm.

use super::{Form, Held, Key, KeyName, Press, form};
use crate::terminal::view::Modes;

pub(super) fn encode(key: Key, modes: Modes) -> Vec<u8> {
    // Programs would take Super+A for a plain A.
    if key.press == Press::Up || !key.held.is_old() {
        return Vec::new();
    }
    let is_application = modes.application_keypad && !key.num_lock;
    if let Some(sign) = keypad(key).filter(|_| is_application) {
        return format!("\x1bO{sign}").into_bytes();
    }
    let key = shifted_function(key);
    if let Some(form) = form(key.name) {
        return named(&form, key, modes).into_bytes();
    }
    let text = match key.name {
        KeyName::Character(character) => typed(character, key.held),
        KeyName::Enter if modes.new_line => "\r\n".to_owned(),
        KeyName::Enter => "\r".to_owned(),
        KeyName::Tab if key.held.has(Held::SHIFT) => "\x1b[Z".to_owned(),
        KeyName::Tab => "\t".to_owned(),
        KeyName::Backspace if key.held.has(Held::CTRL) => "\x08".to_owned(),
        KeyName::Backspace => "\x7f".to_owned(),
        KeyName::Escape => "\x1b".to_owned(),
        _ => String::new(),
    };
    let alt = if key.held.has(Held::ALT) && !text.is_empty() {
        "\x1b"
    } else {
        ""
    };
    format!("{alt}{text}").into_bytes()
}

fn named(form: &Form, key: Key, modes: Modes) -> String {
    let held = key.held.0 + 1;
    let is_function = matches!(key.name, KeyName::Function(_));
    match form {
        Form::Letter(letter) if held > 1 => format!("\x1b[1;{held}{letter}"),
        Form::Letter(letter) if is_function || modes.application_cursor => {
            format!("\x1bO{letter}")
        }
        Form::Letter(letter) => format!("\x1b[{letter}"),
        Form::Number(number) if held > 1 => format!("\x1b[{number};{held}~"),
        Form::Number(number) => format!("\x1b[{number}~"),
    }
}

/// F13 to F24 are F1 to F12 with Shift.
fn shifted_function(key: Key) -> Key {
    match key.name {
        KeyName::Function(number @ 13..) => Key {
            name: KeyName::Function(number - 12),
            held: key.held.with(Held::SHIFT),
            ..key
        },
        _ => key,
    }
}

fn typed(character: char, held: Held) -> String {
    let control = held.has(Held::CTRL).then(|| control(character)).flatten();
    control.unwrap_or(character).to_string()
}

/// `None` if there is no control character for this key.
fn control(character: char) -> Option<char> {
    let byte = match character.to_ascii_lowercase() {
        letter @ 'a'..='z' => letter as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' => 0x1c,
        ']' => 0x1d,
        '^' => 0x1e,
        '_' | '/' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    };
    Some(char::from(byte))
}

/// What the number block sends after `ESC O` in its other mode.
fn keypad(key: Key) -> Option<char> {
    if !key.keypad || !key.held.is_empty() {
        return None;
    }
    Some(match key.name {
        KeyName::Enter => 'M',
        KeyName::Character(digit @ '0'..='9') => char::from(digit as u8 - b'0' + b'p'),
        KeyName::Character('*') => 'j',
        KeyName::Character('+') => 'k',
        KeyName::Character(',') => 'l',
        KeyName::Character('-') => 'm',
        KeyName::Character('.') => 'n',
        KeyName::Character('/') => 'o',
        KeyName::Character('=') => 'X',
        _ => return None,
    })
}
