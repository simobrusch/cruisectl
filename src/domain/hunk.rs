//! The changes of a file, line by line.

use serde::{Deserialize, Serialize};

/// A changed place in a file, with the lines around it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    /// The whole line that starts with `@@`.
    pub header: String,
    pub lines: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub kind: RowKind,
    /// The line number before the change.
    pub old: Option<u32>,
    /// The line number after the change.
    pub new: Option<u32>,
    /// May have tabs. If the line was too long, a mark says so at its end.
    pub text: String,
}

impl Row {
    /// Whatever comes after so many characters is no code.
    pub const MOST: usize = 4_000;

    /// The text without the mark, and whether something is missing.
    pub fn code(&self) -> (&str, bool) {
        let end = self.text.char_indices().nth(Self::MOST);
        end.map_or((&self.text, false), |(end, _)| (&self.text[..end], true))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowKind {
    Same,
    Added,
    Removed,
    /// Git's note that the line before is the last one and has no line break.
    NoNewline,
    /// Our own note that the rest was left out.
    Cut,
}
