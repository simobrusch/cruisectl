//! The place in a text: a cursor on one of its rows, and the rows around it.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::doc::Doc;
use super::search::Match;
use crate::ui::Cmd;

const CURSOR: &str = "▌";

/// A row, described so that it is found again when rows come and go above.
#[derive(Debug, Clone, Default)]
struct Place {
    part: String,
    /// Rows from the start of the part.
    offset: usize,
    /// The row, in case the part is gone.
    index: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Pager {
    /// `None` is the start, or the end of a text that is followed.
    place: Option<Place>,
    /// The cursor's distance from the top of the window.
    row: Cell<usize>,
    height: Cell<usize>,
}

impl Pager {
    /// With the cursor at the start of a part.
    pub fn at_part(part: String) -> Self {
        let place = Place {
            part,
            ..Place::default()
        };
        Self {
            place: Some(place),
            ..Self::default()
        }
    }

    /// The row with the cursor.
    pub fn index(&self, doc: &Doc) -> usize {
        let last = doc.rows.len().saturating_sub(1);
        let Some(place) = &self.place else {
            return if doc.follows { last } else { 0 };
        };
        let mut rows = doc.rows.iter();
        let Some(start) = rows.position(|row| row.part == place.part) else {
            return place.index.min(last);
        };
        let rest = rows.take_while(|row| row.part == place.part).count();
        start + place.offset.min(rest)
    }

    /// Moves the cursor if the command is one for moving.
    pub fn on_cmd(&mut self, cmd: Cmd, doc: &Doc) {
        let index = self.index(doc);
        let last = doc.rows.len().saturating_sub(1);
        let half = (self.height.get() / 2).max(1);
        let row = self.row.get();
        match cmd {
            // Further down there is only what comes next.
            Cmd::MoveDown | Cmd::HalfDown if doc.follows && index == last => self.place = None,
            Cmd::MoveDown => self.set(doc, index + 1, row + 1),
            Cmd::MoveUp => self.set(doc, index.saturating_sub(1), row.saturating_sub(1)),
            // The window moves along with the cursor.
            Cmd::HalfDown => self.set(doc, index + half, row),
            Cmd::HalfUp => self.set(doc, index.saturating_sub(half), row),
            Cmd::Top => self.set(doc, 0, 0),
            Cmd::Bottom if doc.follows => self.place = None,
            Cmd::Bottom => self.set(doc, last, last),
            _ => {}
        }
    }

    /// Goes to a row and leaves room for what follows it.
    pub fn jump(&mut self, doc: &Doc, index: usize) {
        let height = self.height.get();
        let top = self.index(doc).saturating_sub(self.row.get());
        let row = index.checked_sub(top).filter(|row| *row < height * 2 / 3);
        self.set(doc, index, row.unwrap_or(height / 3));
    }

    fn set(&mut self, doc: &Doc, index: usize, row: usize) {
        let index = index.min(doc.rows.len().saturating_sub(1));
        let Some(part) = doc.rows.get(index).map(|row| row.part.clone()) else {
            return;
        };
        let start = doc.rows.iter().position(|row| row.part == part);
        self.place = Some(Place {
            part,
            offset: index - start.unwrap_or(index),
            index,
        });
        self.row.set(row);
    }

    /// Draws the rows, with the cursor in the first column of the area if there
    /// is one. Returns which rows are visible.
    pub fn draw(
        &self,
        frame: &mut Frame,
        area: Rect,
        doc: &Doc,
        (has_cursor, matches): (bool, &[Match]),
    ) -> (usize, usize) {
        let index = self.index(doc);
        let height = usize::from(area.height);
        let top = self.scroll(doc, index, height);
        let text = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(1),
            ..area
        };
        let rows = doc.rows.iter().enumerate().skip(top).take(height);
        for (y, (number, row)) in (area.y..).zip(rows) {
            frame.render_widget(
                &row.line,
                Rect {
                    y,
                    height: 1,
                    ..text
                },
            );
            if has_cursor && number == index {
                let cursor = Line::styled(CURSOR, doc.theme.key());
                frame.render_widget(cursor, Rect::new(area.x, y, 1, 1));
            }
            let first = matches.partition_point(|found| found.row < number);
            let here = matches[first..].iter();
            for found in here.take_while(|found| found.row == number) {
                mark(
                    frame,
                    Rect {
                        y,
                        height: 1,
                        ..text
                    },
                    doc,
                    found,
                );
            }
        }
        (top, (top + height).min(doc.rows.len()))
    }

    /// The first visible row, so that the cursor stays where it was drawn.
    fn scroll(&self, doc: &Doc, index: usize, height: usize) -> usize {
        let end = doc.rows.len().saturating_sub(height);
        let row = match self.place {
            Some(_) => self.row.get().min(height.saturating_sub(1)),
            None => index,
        };
        let top = index.saturating_sub(row).min(end);
        // Following a text keeps its last row at the bottom.
        let top = if index - top >= height { end } else { top };
        self.height.set(height);
        self.row.set(index - top);
        top
    }
}

fn mark(frame: &mut Frame, row: Rect, doc: &Doc, found: &Match) {
    let columns = |number| u16::try_from(number).unwrap_or(u16::MAX);
    let (start, length) = found.columns(doc);
    let place = Rect {
        x: row.x.saturating_add(columns(start)),
        width: columns(length),
        ..row
    };
    let style = doc.theme.warning().reversed();
    frame.buffer_mut().set_style(place.intersection(row), style);
}
