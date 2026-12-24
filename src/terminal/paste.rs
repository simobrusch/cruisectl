//! Pasted text on its way to a program.

use super::view::Modes;
use crate::clean::show_hidden;

/// In bytes. More isn't sent at all: half a text could do something else.
pub const MAX_PASTE: usize = 1024 * 1024;

const START: &str = "\x1b[200~";
const END: &str = "\x1b[201~";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paste {
    /// For the input of the program.
    Ready(Vec<u8>),
    /// The user has to agree first. Without marks, the program takes each line
    /// break for Enter, and a shell would run the lines at once. Or the text
    /// holds signs that nobody can see.
    AskFirst(Vec<u8>),
    TooLong,
}

/// Without control characters except tabs and line breaks. This also removes
/// the end mark that a text may have to break out of the paste.
pub fn encode_paste(text: &str, modes: Modes) -> Paste {
    if text.len() > MAX_PASTE {
        return Paste::TooLong;
    }
    let text = without_controls(text);
    let shown = show_hidden(&text);
    let is_risky = shown != text || (!modes.paste_marks && text.contains('\r'));
    let bytes = if modes.paste_marks && !text.is_empty() {
        [START, &text, END].concat().into_bytes()
    } else {
        text.into_bytes()
    };
    if is_risky {
        Paste::AskFirst(bytes)
    } else {
        Paste::Ready(bytes)
    }
}

/// What the user has to agree to: the text as it would be sent, with a name such
/// as `<U+202E>` for each hidden sign.
pub fn shown_paste(text: &str) -> String {
    show_hidden(&without_controls(text)).replace('\r', "\n")
}

fn without_controls(text: &str) -> String {
    let keep = |c: &char| !c.is_control() || matches!(c, '\t' | '\r');
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    text.chars().filter(keep).collect()
}

#[cfg(test)]
mod tests;
