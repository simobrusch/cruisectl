//! Draws a pane into its area, and nowhere else.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::Clear;

use super::Pane;
use super::cells::find;
use super::look::draw_row;
use super::reader::Reader;
use crate::terminal::Size;
use crate::ui::theme::Theme;

impl Pane {
    /// `is_active` is whether the keys are for this pane, so that it has the
    /// cursor.
    pub fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme, is_active: bool) {
        self.size.set(Size {
            columns: area.width,
            rows: area.height,
        });
        frame.render_widget(Clear, area);
        if let Some(reader) = &self.reader {
            return self.draw_past(frame, area, theme, reader);
        }
        let view = self.view();
        for (row, line) in view.rows.iter().zip(area.rows()) {
            draw_row(frame.buffer_mut(), line, row, theme, |_| None);
        }
        let cursor = view.cursor;
        let place = Position::new(area.x + cursor.column, area.y + cursor.row);
        // The program can have a larger screen than we show.
        if is_active && self.is_typing() && cursor.visible && area.contains(place) {
            frame.set_cursor_position(place);
        }
    }

    fn draw_past(&self, frame: &mut Frame, area: Rect, theme: Theme, reader: &Reader) {
        let cursor = reader.cursor();
        for ((number, line), place) in reader.visible().zip(area.rows()) {
            let found = find(&line.row, &self.search);
            let selected = reader.selected_in(number);
            draw_row(frame.buffer_mut(), place, &line.row, theme, |column| {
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
            });
        }
    }
}
