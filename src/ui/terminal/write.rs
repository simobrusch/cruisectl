//! What goes to the terminal beside the frames.

use std::io::{self, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use crossterm::cursor::SetCursorStyle;
use crossterm::execute;

use crate::terminal::CursorShape;

/// `None` is the shape that the user has set. A program that didn't ask for a
/// shape has a block that doesn't blink, so that means the same.
pub fn cursor(out: &mut impl Write, shape: Option<(CursorShape, bool)>) -> io::Result<()> {
    let style = match shape {
        None | Some((CursorShape::Block, false)) => SetCursorStyle::DefaultUserShape,
        Some((CursorShape::Block, true)) => SetCursorStyle::BlinkingBlock,
        Some((CursorShape::Underline, true)) => SetCursorStyle::BlinkingUnderScore,
        Some((CursorShape::Underline, false)) => SetCursorStyle::SteadyUnderScore,
        Some((CursorShape::Bar, true)) => SetCursorStyle::BlinkingBar,
        Some((CursorShape::Bar, false)) => SetCursorStyle::SteadyBar,
    };
    execute!(out, style)
}

/// Asks the terminal to put the text into the clipboard, which also works over
/// SSH. The text can't end the sequence, as only letters and digits are left.
pub fn copy(out: &mut impl Write, text: &str) -> io::Result<()> {
    write!(out, "\x1b]52;c;{}\x1b\\", STANDARD.encode(text))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_can_end_the_sequence() {
        let mut out = Vec::new();
        copy(&mut out, "a\x1b\\\x07b").expect("write");

        let out = String::from_utf8(out).expect("text");
        assert_eq!(out, "\x1b]52;c;YRtcB2I=\x1b\\");
    }

    #[test]
    fn a_program_without_a_wish_leaves_the_cursor_of_the_user() {
        let written = |shape| {
            let mut out = Vec::new();
            cursor(&mut out, shape).expect("write");
            String::from_utf8(out).expect("text")
        };
        assert_eq!(written(None), "\x1b[0 q");
        assert_eq!(written(Some((CursorShape::Block, false))), "\x1b[0 q");
        assert_eq!(written(Some((CursorShape::Bar, false))), "\x1b[6 q");
    }
}
