//! The short way out of a terminal, which the user can choose. The long one,
//! `Ctrl+\` `Ctrl+n`, always works, so nobody can lock themselves in.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::ui::key::{key_code, name_of, strip_modifier};

/// The letters of the keys that are at the same place on a Russian keyboard.
const LATIN: &str = "qwertyuiopasdfghjklzxcvbnm";
const RUSSIAN: &str = "йцукенгшщзфывапролдячсмить";

const KINDS: &str = "Use Ctrl or Alt with another key, or a function key, such as \"ctrl+g\" \
    or \"f12\".";

/// One key with those that are held with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WayOut {
    code: KeyCode,
    ctrl: bool,
    alt: bool,
}

impl Default for WayOut {
    fn default() -> Self {
        Self {
            code: KeyCode::Char('q'),
            ctrl: true,
            alt: false,
        }
    }
}

impl WayOut {
    /// Reads it from the settings, or says why it can't be one.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (mut rest, mut ctrl, mut alt) = (text.trim(), false, false);
        loop {
            if let Some(after) = strip_modifier(rest, "ctrl") {
                (rest, ctrl) = (after, true);
            } else if let Some(after) = strip_modifier(rest, "alt") {
                (rest, alt) = (after, true);
            } else {
                break;
            }
        }
        let code = function_key(rest).or_else(|| key_code(rest));
        let code = code.ok_or_else(|| format!("\"{text}\" isn't a key. {KINDS}"))?;
        let code = match code {
            KeyCode::Char(c) => KeyCode::Char(lowercase(c)),
            other => other,
        };
        let way_out = Self { code, ctrl, alt };
        match way_out.problem() {
            Some(problem) => Err(format!("\"{text}\" {problem}. {KINDS}")),
            None => Ok(way_out),
        }
    }

    fn problem(self) -> Option<&'static str> {
        let Self { code, ctrl, alt } = self;
        match code {
            KeyCode::F(_) => None,
            _ if !(ctrl || alt) => Some("is needed for typing"),
            KeyCode::Char('\\' | '4') if ctrl => Some("begins the way out that always works"),
            // Without marks around it, a pasted text arrives as such keys.
            KeyCode::Char('h' | 'i' | 'j' | 'm' | '[') if ctrl => {
                Some("is the same as Backspace, Tab, Enter or Esc in many terminals")
            }
            KeyCode::Char('c' | 'd' | 'z') if ctrl && !alt => {
                Some("stops, ends or pauses programs, which can't do without it")
            }
            KeyCode::Char(c) if ctrl && !(c.is_ascii_lowercase() || c == ']' || c == ' ') => {
                Some("doesn't arrive in many terminals")
            }
            KeyCode::Char('[' | 'o') => Some("is how other keys begin in many terminals"),
            KeyCode::Enter | KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab => {
                Some("doesn't arrive in many terminals")
            }
            _ => None,
        }
    }

    /// Whether this key leads out. Shift makes no difference for letters.
    pub fn is(self, event: KeyEvent) -> bool {
        let held = event.modifiers;
        let (code, held) = match event.code {
            // Older terminals send the same for both.
            KeyCode::Char('5') if held == KeyModifiers::CONTROL => (KeyCode::Char(']'), held),
            KeyCode::Char(c) => (
                KeyCode::Char(self.on_this_layout(c)),
                held.difference(KeyModifiers::SHIFT),
            ),
            other => (other, held),
        };
        code == self.code && held == self.held()
    }

    fn on_this_layout(self, c: char) -> char {
        if self.code == KeyCode::Char(lowercase(c)) {
            lowercase(c)
        } else {
            latin(c)
        }
    }

    fn held(self) -> KeyModifiers {
        let mut held = KeyModifiers::NONE;
        held.set(KeyModifiers::CONTROL, self.ctrl);
        held.set(KeyModifiers::ALT, self.alt);
        held
    }

    /// As the user knows it, such as `Ctrl+q`.
    pub fn shown(self) -> String {
        let ctrl = if self.ctrl { "Ctrl+" } else { "" };
        let alt = if self.alt { "Alt+" } else { "" };
        format!("{ctrl}{alt}{}", name_of(self.code))
    }
}

fn function_key(text: &str) -> Option<KeyCode> {
    let number = text.strip_prefix(['f', 'F'])?.parse().ok()?;
    (1..=12).contains(&number).then_some(KeyCode::F(number))
}

fn lowercase(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The letter that the same key has on an English keyboard.
fn latin(c: char) -> char {
    let c = lowercase(c);
    let mut pairs = RUSSIAN.chars().zip(LATIN.chars());
    pairs.find(|(there, _)| *there == c).map_or(c, |(_, c)| c)
}

pub fn is_ctrl(event: KeyEvent, key: char) -> bool {
    let others = event.modifiers.difference(KeyModifiers::SHIFT);
    let is_key = matches!(event.code, KeyCode::Char(c) if latin(c) == key);
    is_key && others == KeyModifiers::CONTROL
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, held: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, held)
    }

    fn char(c: char, held: KeyModifiers) -> KeyEvent {
        key(KeyCode::Char(c), held)
    }

    #[test]
    fn a_combination_or_a_function_key_can_be_set() {
        let (ctrl, alt) = (KeyModifiers::CONTROL, KeyModifiers::ALT);
        let cases = [
            ("ctrl+g", char('g', ctrl), "Ctrl+g"),
            ("Ctrl+G", char('G', ctrl | KeyModifiers::SHIFT), "Ctrl+g"),
            ("ctrl+]", char('5', ctrl), "Ctrl+]"),
            ("ctrl+space", char(' ', ctrl), "Ctrl+Space"),
            ("alt+x", char('x', alt), "Alt+x"),
            ("ctrl+alt+x", char('x', ctrl | alt), "Ctrl+Alt+x"),
            ("ctrl+left", key(KeyCode::Left, ctrl), "Ctrl+Left"),
            ("f12", key(KeyCode::F(12), KeyModifiers::NONE), "F12"),
            ("alt+f2", key(KeyCode::F(2), alt), "Alt+F2"),
        ];
        for (text, event, shown) in cases {
            let way_out = WayOut::parse(text).expect(text);
            assert!(way_out.is(event), "{text}");
            assert_eq!(way_out.shown(), shown);
            assert!(!way_out.is(char('q', ctrl)), "{text}");
        }
        assert_eq!(WayOut::parse("ctrl+q"), Ok(WayOut::default()));
    }

    /// The user could never leave with it, or never type it.
    #[test]
    fn anything_else_is_explained() {
        for text in [
            "",
            "q",
            "Q",
            "esc",
            "enter",
            "left",
            "f0",
            "f13",
            "f1 f2",
            "ctrl+",
            "ctrl+a b",
            "ctrl+\\",
            "ctrl+4",
            "ctrl+i",
            "ctrl+j",
            "Ctrl+J",
            "ctrl+alt+j",
            "ctrl+m",
            "ctrl+h",
            "ctrl+[",
            "ctrl+c",
            "ctrl+d",
            "ctrl+z",
            "ctrl+.",
            "ctrl+1",
            "ctrl+enter",
            "alt+esc",
            "alt+[",
            "alt+tab",
            "ctrl+alt+ö",
            "shift+f1",
            "ctrl+shift+q",
        ] {
            let problem = WayOut::parse(text).expect_err(text);
            assert!(problem.contains("function key"), "{problem}");
        }
    }

    /// A terminal that doesn't mark a paste sends its characters as keys.
    #[test]
    fn no_text_leads_out() {
        let (none, ctrl) = (KeyModifiers::NONE, KeyModifiers::CONTROL);
        let signs = (' '..='~').chain("éßй中".chars());
        let signs = signs.flat_map(|c| [char(c, none), char(c, KeyModifiers::SHIFT)]);
        let others = [KeyCode::Enter, KeyCode::Tab, KeyCode::Backspace];
        let others = others.map(|code| key(code, none));
        // A line feed, and what else ends a line or moves in it.
        let controls = ['j', 'm', 'i', 'h'].map(|c| char(c, ctrl));
        let text: Vec<_> = signs.chain(others).chain(controls).collect();

        let held = ["", "ctrl+", "alt+", "ctrl+alt+"];
        let names = (' '..='~')
            .map(String::from)
            .chain(["space", "enter", "tab", "backspace", "esc", "left", "f1"].map(String::from));
        let settings = names.flat_map(|name| held.map(|held| format!("{held}{name}")));
        let accepted = settings.filter_map(|text| Some((WayOut::parse(&text).ok()?, text)));
        let mut count = 0;
        for (way_out, setting) in accepted {
            let found = text.iter().find(|event| way_out.is(**event));
            assert_eq!(found, None, "{setting}");
            count += 1;
        }
        assert!(count > 40, "{count}");
    }

    #[test]
    fn the_same_key_on_a_russian_keyboard_leads_out() {
        let ctrl = KeyModifiers::CONTROL;
        assert!(WayOut::default().is(char('й', ctrl)));
        assert!(WayOut::default().is(char('Й', ctrl)));
        assert!(!WayOut::default().is(char('й', KeyModifiers::NONE)));
        let way_out = WayOut::parse("alt+x").expect("valid");
        assert!(way_out.is(char('ч', KeyModifiers::ALT)));
        assert_eq!(LATIN.chars().count(), RUSSIAN.chars().count());
    }
}
