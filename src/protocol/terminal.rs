//! What the UI and the engine say about running programs, besides their views.

use serde::{Deserialize, Serialize};

use crate::terminal::{Key, MouseInput};

/// The most that one input may have, in bytes. More is refused, never cut.
pub const MAX_INPUT: usize = 64 * 1024;
/// The most rows of the history in one answer.
pub const HISTORY_PAGE: usize = 200;

/// What the user does with a program. The engine knows how the program wants
/// it, and turns it into bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Key(Key),
    Paste {
        /// Chosen by the client, for the answer.
        number: u64,
        text: String,
        /// Whether the user has seen the answer [`ToUi::AskPaste`] and agreed.
        ///
        /// [`ToUi::AskPaste`]: super::ToUi::AskPaste
        confirmed: bool,
    },
    Mouse(MouseInput),
    /// Whether the user looks at the program now.
    Focus(bool),
}

/// Something that a program wants besides a change of its view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Signal {
    Bell,
    /// A notification: one line of plain text.
    Attention(String),
    /// The program wants this in the clipboard. The user has to agree first. Only
    /// the UI that was typed in last gets this.
    Copy(String),
    CopyTooLong,
}
