//! Draws a pane into its area, and nowhere else.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::Clear;

use super::Pane;
use super::cells::find;
use super::look::draw_row;
use super::reader::Reader;
use crate::ui::theme::Theme;

impl Pane {
    /// The area can have another size than the program, if several panes show it.
    /// In a smaller one, the part with the cursor is shown, but it stands still
    /// under a button that is down.
    /// `is_active` is whether the keys are for this pane, so that it has the
    /// cursor. It isn't shown in what is `covered` by something else.
    pub fn draw(
        &self,
        frame: &mut Frame,
        area: Rect,
        theme: Theme,
        is_active: bool,
        covered: Rect,
    ) {
        frame.render_widget(Clear, area);
        if let Some(reader) = &self.reader {
            return self.draw_past(frame, area, theme, reader);
        }
        let view = self.view();
        let (column, row) = self.first_cell(area);
        let rows = view.rows.iter().skip(row.into());
        for (row, line) in rows.zip(area.rows()) {
            draw_row(frame.buffer_mut(), line, row, column, theme, |_| None);
        }
        let cursor = view.cursor;
        let is_shown = is_active && self.is_typing() && cursor.visible;
        if is_shown && cursor.column >= column && cursor.row >= row {
            let (x, y) = (cursor.column - column, cursor.row - row);
            let place = Position::new(area.x.saturating_add(x), area.y.saturating_add(y));
            if area.contains(place) && !covered.contains(place) {
                frame.set_cursor_position(place);
            }
        }
    }

    /// The column and the row of the program in the top left corner of the area.
    pub(super) fn first_cell(&self, area: Rect) -> (u16, u16) {
        let (size, (column, row)) = match &self.reader {
            Some(reader) => (reader.size(), reader.cursor_in_view()),
            None => {
                let cursor = self.view.cursor;
                (self.view.size, (cursor.column, cursor.row))
            }
        };
        let pressed = self.pointer.part_in(area);
        match pressed.filter(|_| self.is_reading()) {
            Some((true, first)) => first,
            Some((false, (left, top))) => {
                (kept(left, area.width, column), kept(top, area.height, row))
            }
            None => (
                first(size.columns, area.width, column),
                first(size.rows, area.height, row),
            ),
        }
    }

    fn draw_past(&self, frame: &mut Frame, area: Rect, theme: Theme, reader: &Reader) {
        let cursor = reader.cursor();
        let (first, row) = self.first_cell(area);
        let lines = reader.visible().skip(row.into());
        for ((number, line), place) in lines.zip(area.rows()) {
            let found = find(&line.row, &self.search);
            let selected = reader.selected_in(number);
            draw_row(
                frame.buffer_mut(),
                place,
                &line.row,
                first,
                theme,
                |column| {
                    if (number, column) == (cursor.line, cursor.column) {
                        // It has to differ from the selection around it.
                        return Some(theme.pointer());
                    }
                    let is_selected =
                        selected.is_some_and(|(first, last)| (first..=last).contains(&column));
                    let mut found = found.iter();
                    let is_found = found.any(|(first, end)| (*first..*end).contains(&column));
                    let style = match (is_selected, is_found) {
                        (true, _) => theme.selected(),
                        (_, true) => theme.found(),
                        _ => return None,
                    };
                    Some(Style::new().patch(style))
                },
            );
        }
    }
}

/// Where to begin so that the cursor is in view, as far left or up as possible.
fn first(length: u16, room: u16, cursor: u16) -> u16 {
    let last = length.saturating_sub(room);
    cursor.saturating_add(1).saturating_sub(room).min(last)
}

/// Begins where it did, or as near to it as the cursor allows.
fn kept(first: u16, room: u16, cursor: u16) -> u16 {
    let least = cursor.saturating_add(1).saturating_sub(room.max(1));
    first.clamp(least, cursor)
}
