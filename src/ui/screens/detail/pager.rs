//! The place in a text: a cursor on one of its rows, and the rows around it.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::doc::Doc;
use super::search::Match;
use crate::ui::Cmd;
use crate::ui::hits::{Hits, RowId, Target};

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

    /// The same with so many rows above it.
    pub fn below(self, rows: usize) -> Self {
        self.row.set(rows);
        self
    }

    /// The row with the cursor.
    pub fn index(&self, doc: &Doc) -> usize {
        let last = doc.rows.len().saturating_sub(1);
        let Some(place) = &self.place else {
            return if doc.follows { last } else { 0 };
        };
        let Some(start) = doc.start(&place.part) else {
            return place.index.min(last);
        };
        let is_in_part = |index: &usize| {
            let row = doc.rows.get(*index);
            row.is_some_and(|row| row.part == place.part)
        };
        // Most parts are as long as before, so nothing has to be counted.
        let at = Some(start + place.offset).filter(is_in_part);
        at.unwrap_or_else(|| {
            (start..doc.rows.len())
                .take_while(is_in_part)
                .last()
                .unwrap_or(start)
        })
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

    /// Puts the cursor on a visible row without moving the text.
    pub fn go_to(&mut self, doc: &Doc, index: usize) {
        let top = self.index(doc).saturating_sub(self.row.get());
        if doc.follows && index + 1 == doc.rows.len() {
            self.place = None;
        } else {
            self.set(doc, index, index.saturating_sub(top));
        }
    }

    /// Scrolls so many lines down, or up if negative. The cursor comes along
    /// only if it would leave the view.
    pub fn wheel(&mut self, doc: &Doc, lines: isize) {
        let height = self.height.get();
        let (index, end) = (self.index(doc), doc.rows.len().saturating_sub(height));
        let top = index.saturating_sub(self.row.get()).min(end);
        let target = top.saturating_add_signed(lines).min(end);
        if doc.follows && target == end && lines > 0 {
            self.place = None;
        } else if target != top {
            let last = target + height.saturating_sub(1);
            let index = index.clamp(target, last);
            self.set(doc, index, index - target);
        }
    }

    /// Makes visible rows and their links clickable. The area is that of
    /// [`draw`](Self::draw); `target` gets the row and the number of a link.
    pub fn place(
        hits: &Hits,
        area: Rect,
        doc: &Doc,
        (top, bottom): (usize, usize),
        target: impl Fn(RowId, Option<usize>) -> Target,
    ) {
        for (index, place) in (top..bottom).zip(area.rows()) {
            let (Some(id), Some(row)) = (doc.row_id(index), doc.rows.get(index)) else {
                continue;
            };
            hits.add(place, target(id.clone(), None));
            for (number, (columns, _)) in row.links.iter().enumerate() {
                // The cursor has the first column.
                let parts = [
                    (columns.start + 1, None),
                    (columns.len(), Some(target(id.clone(), Some(number)))),
                ];
                hits.add_row(place, parts);
            }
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
        let start = doc.start(&part);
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
        // A pane can be so small that nothing fits.
        let end = doc.rows.len().saturating_sub(height.max(1));
        let row = match self.place {
            Some(_) => self.row.get().min(height.saturating_sub(1)),
            None => index,
        };
        let top = index.saturating_sub(row).min(end);
        // Following a text keeps its last row at the bottom.
        let top = if height > 0 && index - top >= height {
            end
        } else {
            top
        };
        self.height.set(height);
        self.row.set(index.saturating_sub(top));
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
