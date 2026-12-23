//! A row of the screen: checked text without control characters.

use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use super::answers::Rgb;

/// How long the JSON around a text is at most.
const ROOM_PER_RUN: usize = 56;
const ROOM_PER_ROW: usize = 32;

/// What stands in one row. The rest of the row is blank.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub runs: Vec<Run>,
    /// Whether the text goes on in the next row, because it didn't fit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wraps: bool,
}

/// Text that looks the same all over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    /// How many cells the text takes. Libraries disagree about emoji, so the
    /// width has to come from here and from [`Run::cells`].
    pub width: u16,
    pub style: Style,
    /// The number of an address in the view or page that has this row. It
    /// comes from the program, so show its host before it is opened.
    pub link: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub foreground: Color,
    pub background: Color,
    pub underline: Underline,
    pub underline_color: Color,
    pub marks: Marks,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Color {
    /// Of the terminal that shows it.
    #[default]
    Default,
    Indexed(u8),
    Rgb(Rgb),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// Any of the constants, added up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks(pub(super) u8);

impl Marks {
    pub const BOLD: Self = Self(1);
    pub const DIM: Self = Self(1 << 1);
    pub const ITALIC: Self = Self(1 << 2);
    pub const REVERSE: Self = Self(1 << 3);
    pub const HIDDEN: Self = Self(1 << 4);
    pub const STRUCK: Self = Self(1 << 5);

    pub fn has(self, mark: Self) -> bool {
        self.0 & mark.0 == mark.0
    }

    #[must_use]
    pub fn with(self, mark: Self) -> Self {
        Self(self.0 | mark.0)
    }
}

impl Row {
    /// The text without its looks.
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// How many cells are taken.
    pub fn width(&self) -> u16 {
        self.runs.iter().map(|run| run.width).sum()
    }

    /// Adds one cell.
    pub(super) fn push(&mut self, cell: &Cell<'_>) {
        let looks_same = |run: &Run| run.style == cell.style && run.link == cell.link;
        if !self.runs.last().is_some_and(looks_same) {
            self.runs.push(Run {
                style: cell.style,
                link: cell.link,
                ..Run::default()
            });
        }
        if let Some(run) = self.runs.last_mut() {
            run.text.push(cell.character);
            run.text.push_str(cell.accents);
            run.width += cell.width;
        }
    }

    /// The same text without its looks, as one run.
    pub(super) fn plain(self) -> Self {
        let run = Run {
            text: self.text(),
            width: self.width(),
            ..Run::default()
        };
        let row = Self {
            runs: vec![run],
            wraps: self.wraps,
        };
        row.trimmed()
    }

    /// At most how many bytes it has as JSON.
    pub(super) fn size(&self) -> usize {
        let escaped = |run: &Run| {
            run.text
                .bytes()
                .filter(|b| matches!(b, b'"' | b'\\'))
                .count()
        };
        let size = |run: &Run| ROOM_PER_RUN + run.text.len() + escaped(run);
        ROOM_PER_ROW + self.runs.iter().map(size).sum::<usize>()
    }

    /// Without the blank cells at the end, which look like nothing.
    pub(super) fn trimmed(mut self) -> Self {
        while let Some(last) = self.runs.last_mut() {
            if last.style != Style::default() || last.link.is_some() {
                break;
            }
            let kept = last.text.trim_end_matches(' ').len();
            let blank = last.text.len() - kept;
            last.text.truncate(kept);
            last.width -= u16::try_from(blank).unwrap_or(last.width);
            if kept > 0 {
                break;
            }
            self.runs.pop();
        }
        self
    }
}

pub(super) struct Cell<'a> {
    pub(super) character: char,
    pub(super) accents: &'a str,
    pub(super) width: u16,
    pub(super) style: Style,
    pub(super) link: Option<u32>,
}

impl Run {
    /// The text of each cell and whether it takes one or two columns.
    pub fn cells(&self) -> impl Iterator<Item = (&str, u16)> {
        let mut rest = self.text.as_str();
        std::iter::from_fn(move || {
            let first = rest.chars().next()?;
            let mut after = rest.char_indices().skip(1);
            let end = after.find(|(_, c)| c.width() != Some(0));
            let (cell, others) = rest.split_at(end.map_or(rest.len(), |(end, _)| end));
            rest = others;
            Some((cell, if first.width() == Some(2) { 2 } else { 1 }))
        })
    }
}

#[cfg(test)]
mod tests;
