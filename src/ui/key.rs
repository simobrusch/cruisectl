//! A single key press, its setting syntax and its display text.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::suggest::{closest, distance};

/// Keys that have a name in the settings and on the screen.
const NAMED: &[(&str, &str, KeyCode)] = &[
    ("enter", "Enter", KeyCode::Enter),
    ("esc", "Esc", KeyCode::Esc),
    ("tab", "Tab", KeyCode::Tab),
    ("space", "Space", KeyCode::Char(' ')),
    ("up", "Up", KeyCode::Up),
    ("down", "Down", KeyCode::Down),
    ("left", "Left", KeyCode::Left),
    ("right", "Right", KeyCode::Right),
    ("pgup", "PgUp", KeyCode::PageUp),
    ("pgdn", "PgDn", KeyCode::PageDown),
    ("home", "Home", KeyCode::Home),
    ("end", "End", KeyCode::End),
    ("shift+tab", "Shift+Tab", KeyCode::BackTab),
];

const MODIFIERS: [&str; 2] = ["ctrl", "alt"];

/// A key as the key map sees it. Shift is part of the character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    code: KeyCode,
    ctrl: bool,
    alt: bool,
}

impl Key {
    fn new(code: KeyCode, ctrl: bool, alt: bool) -> Self {
        let code = match code {
            KeyCode::Char(c) if ctrl => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        Self { code, ctrl, alt }
    }

    /// `None` for key releases and for keys that cannot be bound.
    pub fn from_event(event: KeyEvent) -> Option<Self> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        let shift = event.modifiers.contains(KeyModifiers::SHIFT);
        let code = match event.code {
            KeyCode::Char(c) if shift => KeyCode::Char(c.to_uppercase().next().unwrap_or(c)),
            code @ KeyCode::Char(_) => code,
            code if NAMED.iter().any(|(_, _, named)| *named == code) => code,
            _ => return None,
        };
        let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        let alt = event.modifiers.contains(KeyModifiers::ALT);
        // Some terminals report AltGr as Ctrl+Alt, for example for `]` on
        // Swiss and German keyboards.
        if ctrl && alt && could_be_alt_gr(code) && code != KeyCode::Char(' ') {
            return Some(Self::new(code, false, false));
        }
        // Older terminals send the same byte for Ctrl+\ and Ctrl+4, and
        // crossterm reports it as Ctrl+4.
        let code = match code {
            KeyCode::Char('4') if ctrl && !alt => KeyCode::Char('\\'),
            other => other,
        };
        Some(Self::new(code, ctrl, alt))
    }

    /// Whether live terminals need this key for themselves.
    pub(super) fn is_reserved(self) -> bool {
        self.ctrl && !self.alt && matches!(self.code, KeyCode::Char('q' | '\\' | '4'))
    }

    fn display(self) -> String {
        let ctrl = if self.ctrl { "Ctrl+" } else { "" };
        let alt = if self.alt { "Alt+" } else { "" };
        format!("{ctrl}{alt}{}", name_of(self.code))
    }

    fn is_plain_character(self) -> bool {
        !self.ctrl && !self.alt && matches!(self.code, KeyCode::Char(c) if c != ' ')
    }
}

/// What the user calls the key.
pub(super) fn name_of(code: KeyCode) -> String {
    match NAMED.iter().find(|(_, _, named)| *named == code) {
        Some((_, shown, _)) => (*shown).to_string(),
        None => code.to_string(),
    }
}

/// The key as simple terminals send it: there, some combinations are the same as
/// a key of its own. For our own screens, so that they work the same everywhere.
pub(super) fn as_everywhere(event: KeyEvent) -> KeyEvent {
    let code = match event.code {
        KeyCode::Char('[') => KeyCode::Esc,
        KeyCode::Char('i') => KeyCode::Tab,
        KeyCode::Char('m') => KeyCode::Enter,
        _ => return event,
    };
    if event.modifiers != KeyModifiers::CONTROL {
        return event;
    }
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        ..event
    }
}

/// Whether Ctrl+Alt with this key may just be `AltGr` typing a character.
fn could_be_alt_gr(code: KeyCode) -> bool {
    matches!(code, KeyCode::Char(c) if !c.is_ascii_alphanumeric())
}

/// Removes `ctrl+` or `alt+` from the start, if a key follows.
pub(super) fn strip_modifier<'a>(text: &'a str, modifier: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(modifier.len() + 1)?;
    let found = start.strip_suffix('+')?.eq_ignore_ascii_case(modifier);
    (found && !rest.is_empty()).then_some(rest)
}

fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn parse_key(token: &str) -> Result<Key, String> {
    let (mut rest, mut ctrl, mut alt) = (token, false, false);
    loop {
        if let Some(after) = strip_modifier(rest, "ctrl") {
            (rest, ctrl) = (after, true);
        } else if let Some(after) = strip_modifier(rest, "alt") {
            (rest, alt) = (after, true);
        } else {
            break;
        }
    }
    match key_code(rest) {
        Some(code) if ctrl && alt && could_be_alt_gr(code) => {
            Err(format!("\"{token}\" can't be told apart from AltGr."))
        }
        Some(code) => Ok(Key::new(code, ctrl, alt)),
        None => Err(unknown_key(token, &token[..token.len() - rest.len()], rest)),
    }
}

/// The key that a name or a single character stands for.
pub(super) fn key_code(text: &str) -> Option<KeyCode> {
    NAMED
        .iter()
        .find(|(name, _, _)| name.eq_ignore_ascii_case(text))
        .map(|(_, _, code)| *code)
        .or_else(|| single_char(text).map(KeyCode::Char))
}

fn unknown_key(token: &str, modifiers: &str, rest: &str) -> String {
    let help = match correction(rest) {
        Some(meant) => format!("Did you mean \"{modifiers}{meant}\"?"),
        None => {
            let names: Vec<_> = NAMED.iter().map(|(name, _, _)| *name).collect();
            format!("Use a character or one of: {}.", names.join(", "))
        }
    };
    format!("\"{token}\" isn't a key. {help}")
}

/// What was probably meant by a key that could not be read.
fn correction(wrong: &str) -> Option<String> {
    match wrong.split_once('+') {
        // Shift is written as the capital letter itself.
        Some((modifier, key)) if modifier.eq_ignore_ascii_case("shift") => match single_char(key) {
            Some(c) => Some(c.to_uppercase().collect()),
            None => close_name(key),
        },
        Some((modifier, key)) if !key.is_empty() => key_code(key).map(|_| {
            let modifier = closest(&modifier.to_lowercase(), MODIFIERS);
            format!("{modifier}+{key}")
        }),
        _ => close_name(wrong),
    }
}

/// The key name that `wrong` is a slip of: one change away, two letters
/// swapped, or two changes in a longer word.
fn close_name(wrong: &str) -> Option<String> {
    let wrong = wrong.to_lowercase();
    let name = closest(&wrong, NAMED.iter().map(|(name, _, _)| *name));
    let letters = |text: &str| {
        let mut letters: Vec<_> = text.chars().collect();
        letters.sort_unstable();
        letters
    };
    let long = wrong.len() >= 4 && name.len() >= 4;
    let close = match distance(&wrong, name) {
        0 | 1 => true,
        2 => long || letters(&wrong) == letters(name),
        _ => false,
    };
    close.then(|| name.to_string())
}

/// Reads a key or a sequence such as `g g` or `ctrl+w h` from the settings.
pub fn parse_sequence(text: &str) -> Result<Vec<Key>, String> {
    let keys: Result<Vec<_>, _> = text.split_whitespace().map(parse_key).collect();
    match keys {
        Ok(keys) if keys.is_empty() => Err("the key is empty.".to_string()),
        other => other,
    }
}

/// Short text for the help screen, for example `gg` or `Ctrl+w h`.
pub fn display(keys: &[Key]) -> String {
    let together = keys.iter().all(|key| key.is_plain_character());
    let shown: Vec<_> = keys.iter().map(|key| key.display()).collect();
    shown.join(if together { "" } else { " " })
}

#[cfg(test)]
mod tests;
