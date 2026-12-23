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
    AskFirst {
        bytes: Vec<u8>,
        /// The text with a name such as `<U+202E>` for each hidden sign.
        shown: String,
    },
    TooLong,
}

/// Without control characters except tabs and line breaks. This also removes
/// the end mark that a text may have to break out of the paste.
pub fn encode_paste(text: &str, modes: Modes) -> Paste {
    if text.len() > MAX_PASTE {
        return Paste::TooLong;
    }
    let keep = |c: &char| !c.is_control() || matches!(c, '\t' | '\r');
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let text: String = text.chars().filter(keep).collect();
    let shown = show_hidden(&text);
    let is_risky = shown != text || (!modes.paste_marks && text.contains('\r'));
    let bytes = if modes.paste_marks && !text.is_empty() {
        [START, &text, END].concat().into_bytes()
    } else {
        text.into_bytes()
    };
    if is_risky {
        let shown = shown.replace('\r', "\n");
        Paste::AskFirst { bytes, shown }
    } else {
        Paste::Ready(bytes)
    }
}

#[cfg(test)]
mod tests;
