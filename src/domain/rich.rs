//! Formatted text, such as the description of a story, as the UI draws it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    Paragraph(Vec<Span>),
    /// The level, from 1 to 6, and the text.
    Heading(u8, Vec<Span>),
    /// One entry of a list. `marker` is empty for a further paragraph of the
    /// entry before.
    Item {
        depth: u8,
        marker: String,
        spans: Vec<Span>,
    },
    Code {
        language: Option<String>,
        text: String,
    },
    Quote(Vec<Block>),
    /// Rows of cells.
    Table(Vec<Vec<Vec<Span>>>),
    /// A part that Jira folds away under its title.
    Expand {
        title: String,
        blocks: Vec<Block>,
    },
    Panel {
        kind: String,
        blocks: Vec<Block>,
    },
    Rule,
    /// Something we can't draw, by the text inside it.
    Unknown(String),
    /// Our own words where the document holds nothing to show, such as
    /// `[extension]`.
    Label(String),
}

/// A piece of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four marks that can be combined freely"
)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: Option<String>,
}
