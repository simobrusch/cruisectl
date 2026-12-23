//! Keys on their way to a program.
//!
//! We get names of keys, not bytes. Which bytes a program expects depends on
//! what it asked for.

mod kitty;
mod legacy;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use serde::{Deserialize, Serialize};

use super::view::Modes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub name: KeyName,
    pub held: Held,
    pub press: Press,
    /// Whether it is on the number block.
    pub keypad: bool,
    /// Whether Num Lock is on, as far as the terminal tells.
    pub num_lock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyName {
    /// As typed, so with Shift a capital letter.
    Character(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Insert,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F24.
    Function(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Down,
    Repeat,
    Up,
}

/// The keys held down with another: any of the constants, added up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held(u8);

impl Held {
    // The values are those that programs get.
    pub const SHIFT: Self = Self(1);
    pub const ALT: Self = Self(1 << 1);
    pub const CTRL: Self = Self(1 << 2);
    pub const SUPER: Self = Self(1 << 3);
    pub const HYPER: Self = Self(1 << 4);
    pub const META: Self = Self(1 << 5);

    pub fn has(self, key: Self) -> bool {
        self.0 & key.0 == key.0
    }

    #[must_use]
    pub fn with(self, key: Self) -> Self {
        Self(self.0 | key.0)
    }

    /// Whether the old forms have a number for all of these keys.
    fn is_old(self) -> bool {
        self.0 < Self::SUPER.0
    }

    fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// Whether a character stays text with these keys.
    fn types_text(self) -> bool {
        self.is_empty() || self == Self::SHIFT
    }
}

impl Key {
    pub fn new(name: KeyName) -> Self {
        Self {
            name,
            held: Held::default(),
            press: Press::Down,
            keypad: false,
            num_lock: false,
        }
    }

    /// `None` for keys that no program gets, such as Caps Lock.
    ///
    /// `is_exact` tells whether the terminal around us uses Kitty's protocol.
    /// Without it, some terminals report `AltGr` as Ctrl+Alt, for example for
    /// `]` on Swiss and German keyboards. So Ctrl+Alt with a sign, or with
    /// any letter outside of ASCII, is then only that character.
    pub fn from_event(event: KeyEvent, is_exact: bool) -> Option<Self> {
        let modifiers = [
            (KeyModifiers::SHIFT, Held::SHIFT),
            (KeyModifiers::ALT, Held::ALT),
            (KeyModifiers::CONTROL, Held::CTRL),
            (KeyModifiers::SUPER, Held::SUPER),
            (KeyModifiers::HYPER, Held::HYPER),
            (KeyModifiers::META, Held::META),
        ];
        let is_held = |(flag, _): &(KeyModifiers, _)| event.modifiers.contains(*flag);
        let held = modifiers.into_iter().filter(is_held);
        let mut held = held.fold(Held::default(), |held, (_, key)| held.with(key));
        let name = name(event.code)?;
        if event.code == KeyCode::BackTab {
            held = held.with(Held::SHIFT);
        }
        if !is_exact && is_alt_gr(name, held) {
            held = Held::default();
        }
        Some(Self {
            name,
            held,
            press: match event.kind {
                KeyEventKind::Press => Press::Down,
                KeyEventKind::Repeat => Press::Repeat,
                KeyEventKind::Release => Press::Up,
            },
            keypad: event.state.contains(KeyEventState::KEYPAD),
            num_lock: event.state.contains(KeyEventState::NUM_LOCK),
        })
    }

    /// Terminals without Kitty's protocol send the same byte for Ctrl+\ and
    /// Ctrl+4, and crossterm calls it Ctrl+4. The same goes for the next
    /// three. The digits are the rarer keys.
    fn with_sign(self) -> Self {
        let name = match self.name {
            KeyName::Character('4') => KeyName::Character('\\'),
            KeyName::Character('5') => KeyName::Character(']'),
            KeyName::Character('6') => KeyName::Character('^'),
            KeyName::Character('7') => KeyName::Character('_'),
            other => other,
        };
        let changes = self.held.has(Held::CTRL) && !self.keypad;
        if changes { Self { name, ..self } } else { self }
    }
}

fn name(code: KeyCode) -> Option<KeyName> {
    Some(match code {
        KeyCode::Char(character) => KeyName::Character(character),
        KeyCode::Enter => KeyName::Enter,
        KeyCode::Tab | KeyCode::BackTab => KeyName::Tab,
        KeyCode::Backspace => KeyName::Backspace,
        KeyCode::Esc => KeyName::Escape,
        KeyCode::Insert => KeyName::Insert,
        KeyCode::Delete => KeyName::Delete,
        KeyCode::Left => KeyName::Left,
        KeyCode::Right => KeyName::Right,
        KeyCode::Up => KeyName::Up,
        KeyCode::Down => KeyName::Down,
        KeyCode::Home => KeyName::Home,
        KeyCode::End => KeyName::End,
        KeyCode::PageUp => KeyName::PageUp,
        KeyCode::PageDown => KeyName::PageDown,
        KeyCode::F(number @ 1..=24) => KeyName::Function(number),
        _ => return None,
    })
}

fn is_alt_gr(name: KeyName, held: Held) -> bool {
    let is_typed =
        matches!(name, KeyName::Character(c) if !c.is_ascii() || c.is_ascii_punctuation());
    is_typed && held.has(Held::CTRL.with(Held::ALT))
}

/// The bytes for the input of a program with these modes. Empty if the program
/// doesn't want to know, as for most releases.
pub fn encode_key(key: Key, modes: Modes) -> Vec<u8> {
    let key = key.with_sign();
    if modes.keyboard == 0 {
        legacy::encode(key, modes)
    } else {
        kitty::encode(key, modes)
    }
}

/// How a key without a character of its own is written.
enum Form {
    /// `ESC [ A`
    Letter(char),
    /// `ESC [ 5 ~`
    Number(u8),
}

/// `None` for keys that have a character or a byte.
fn form(name: KeyName) -> Option<Form> {
    Some(match name {
        KeyName::Up => Form::Letter('A'),
        KeyName::Down => Form::Letter('B'),
        KeyName::Right => Form::Letter('C'),
        KeyName::Left => Form::Letter('D'),
        KeyName::End => Form::Letter('F'),
        KeyName::Home => Form::Letter('H'),
        KeyName::Insert => Form::Number(2),
        KeyName::Delete => Form::Number(3),
        KeyName::PageUp => Form::Number(5),
        KeyName::PageDown => Form::Number(6),
        KeyName::Function(1) => Form::Letter('P'),
        KeyName::Function(2) => Form::Letter('Q'),
        KeyName::Function(3) => Form::Letter('R'),
        KeyName::Function(4) => Form::Letter('S'),
        KeyName::Function(5) => Form::Number(15),
        KeyName::Function(number @ 6..=10) => Form::Number(number + 11),
        KeyName::Function(number @ 11..=12) => Form::Number(number + 12),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
