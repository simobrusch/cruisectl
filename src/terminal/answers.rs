//! What we tell a program that asks.
//!
//! An answer arrives like typed text, and a shell would run it. So it only
//! holds fixed text and numbers, never anything that a program chose.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::keyboard::Keyboard;

pub(super) const VERSION: &str = concat!("\x1bP>|cruisectl ", env!("CARGO_PKG_VERSION"), "\x1b\\");
pub(super) const STATUS_SUPPORT: &str = "\x1b]7501;?\
     :states=idle,working,done,blocked,error\
     :kinds=permission,question,auth\x1b\\";

/// Red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The colors of the user's terminal. Programs ask for them to find out
/// whether it is light or dark. A question for an unknown one gets no answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colors {
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
    pub cursor: Option<Rgb>,
    pub indexed: BTreeMap<u8, Rgb>,
}

impl Colors {
    /// The emulator counts the defaults after the 256 numbers.
    pub(super) fn get(&self, index: usize) -> Option<Rgb> {
        match index {
            256 => self.foreground,
            257 => self.background,
            258 => self.cursor,
            _ => self.indexed.get(&u8::try_from(index).ok()?).copied(),
        }
    }
}

/// Whether an update is open.
pub(super) fn update(is_open: bool) -> &'static str {
    if is_open {
        "\x1b[?2026;1$y"
    } else {
        "\x1b[?2026;2$y"
    }
}

pub(super) fn keyboard(keyboard: &Keyboard, alternate: bool) -> String {
    format!("\x1b[?{}u", keyboard.flags(alternate))
}

/// Whether an answer of the emulator is only numbers in the form of a command.
pub(super) fn is_harmless(answer: &str) -> bool {
    let Some(rest) = answer.strip_prefix("\x1b[") else {
        return false;
    };
    let end = rest.trim_start_matches(|c: char| c.is_ascii_digit() || ";?>$".contains(c));
    end.len() == 1 && end.bytes().all(|byte| byte.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests;
