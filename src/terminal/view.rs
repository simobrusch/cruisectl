//! All that a screen shows, and what changed since the last time.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Size;
use super::links::Addresses;
use super::rows::Row;

/// The default is a view of nothing: without rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub size: Size,
    /// The number of the first row. It grows as the text moves up, and a line
    /// keeps its own. With another width, all lines get new ones.
    pub first: u64,
    /// As many as the size has.
    pub rows: Vec<Row>,
    /// For the links in the rows.
    pub links: Addresses,
    /// It is always inside of the view.
    pub cursor: Cursor,
    /// One line, or empty.
    pub title: String,
    pub modes: Modes,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    /// Both from 0.
    pub row: u16,
    pub column: u16,
    pub shape: CursorShape,
    pub blinks: bool,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// How a program wants its input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "programs turn each of these on and off on its own"
)]
pub struct Modes {
    /// Another form for the arrow keys, Home and End.
    pub application_cursor: bool,
    /// Another form for the number block.
    pub application_keypad: bool,
    /// Enter is a carriage return and a line feed.
    pub new_line: bool,
    /// Pasted text gets a mark at both ends.
    pub paste_marks: bool,
    /// The program wants to know when it gets or loses the focus.
    pub focus: bool,
    /// The screen without a history, which editors and pagers use.
    pub alternate_screen: bool,
    /// The wheel moves with arrow keys on the alternate screen.
    pub wheel_as_arrows: bool,
    pub mouse: MouseEvents,
    pub mouse_format: MouseFormat,
    /// The flags of Kitty's keyboard protocol.
    pub keyboard: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseEvents {
    #[default]
    None,
    Clicks,
    ClicksAndDrags,
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseFormat {
    /// One byte per number, so nothing beyond column 223.
    #[default]
    Bytes,
    /// The same with one character per number.
    Characters,
    Digits,
}

/// A part of the history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The number of the first row, as in [`View::first`].
    pub first: u64,
    /// From top to bottom. In a very small window they are wider than the
    /// view, because nothing of them is cut off.
    pub rows: Vec<Row>,
    /// For the links in the rows.
    pub links: Addresses,
    /// Whether there are lines above these.
    pub more: bool,
}

/// What turns an older view into a newer one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub size: Option<Size>,
    pub first: Option<u64>,
    /// The number of each changed row, and what it shows now.
    pub rows: Vec<(u16, Row)>,
    /// Those that the older view doesn't have.
    pub links: Addresses,
    pub cursor: Option<Cursor>,
    pub title: Option<String>,
    pub modes: Option<Modes>,
}

impl View {
    pub(super) fn blank(size: Size) -> Self {
        Self {
            size,
            first: 0,
            rows: vec![Row::default(); usize::from(size.rows)],
            links: Addresses::default(),
            cursor: Cursor::default(),
            title: String::new(),
            modes: Modes::default(),
        }
    }

    pub fn changes_since(&self, old: &View) -> Changes {
        let numbered = (0..).zip(&self.rows);
        let changed = numbered.filter(|(number, row)| {
            old.rows
                .get(usize::from(*number))
                .unwrap_or(&Row::default())
                != *row
        });
        Changes {
            size: (self.size != old.size).then_some(self.size),
            first: (self.first != old.first).then_some(self.first),
            rows: changed.map(|(number, row)| (number, row.clone())).collect(),
            links: self.links.missing_in(&old.links),
            cursor: (self.cursor != old.cursor).then_some(self.cursor),
            title: (self.title != old.title).then(|| self.title.clone()),
            modes: (self.modes != old.modes).then_some(self.modes),
        }
    }
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Both in one step: these, and then the later ones.
    #[must_use]
    pub fn then(self, later: Self) -> Self {
        let rows_of = |size: Option<Size>| size.map(|size| size.rows);
        let mut rows: BTreeMap<u16, Row> = self.rows.into_iter().collect();
        if let Some(count) = rows_of(self.size) {
            rows.retain(|number, _| *number < count);
            // What a smaller view cut off doesn't come back with a larger one.
            let new = count..rows_of(later.size).unwrap_or(count);
            rows.extend(new.map(|number| (number, Row::default())));
        }
        if let Some(count) = rows_of(later.size) {
            rows.retain(|number, _| *number < count);
        }
        rows.extend(later.rows);
        let mut links = self.links;
        links.update(later.links, rows.values());
        Self {
            size: later.size.or(self.size),
            first: later.first.or(self.first),
            rows: rows.into_iter().collect(),
            links,
            cursor: later.cursor.or(self.cursor),
            title: later.title.or(self.title),
            modes: later.modes.or(self.modes),
        }
    }

    /// Only right for the view that the changes were made for.
    pub fn apply(self, view: &mut View) {
        if let Some(size) = self.size {
            view.size = size;
            view.rows.resize(usize::from(size.rows), Row::default());
        }
        view.first = self.first.unwrap_or(view.first);
        for (number, row) in self.rows {
            if let Some(place) = view.rows.get_mut(usize::from(number)) {
                *place = row;
            }
        }
        view.links.update(self.links, &view.rows);
        view.cursor = self.cursor.unwrap_or(view.cursor);
        view.modes = self.modes.unwrap_or(view.modes);
        if let Some(title) = self.title {
            view.title = title;
        }
    }
}

#[cfg(test)]
mod tests;
