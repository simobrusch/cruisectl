//! A list from which the user chooses one entry, also by typing a part of its name.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};

use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, pad, width};
use crate::ui::theme::Theme;

pub const CURSOR: &str = "▌";
const GAP: &str = "  ";
const SEARCH: &str = "Search > ";
const NOTHING_FOUND: &str = "Nothing matches.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What a click names.
    pub id: String,
    pub name: String,
    /// A word about it, or nothing.
    pub note: String,
}

impl Entry {
    pub fn new(id: &str, name: &str, note: &str) -> Self {
        Self {
            id: id.to_string(),
            name: clean(name),
            note: clean(note),
        }
    }
}

#[derive(Debug, Default)]
pub struct List {
    entries: Vec<Entry>,
    search: Input,
    /// Among those that match.
    cursor: usize,
    /// The first visible entry of the last frame.
    top: Cell<usize>,
}

impl List {
    pub fn new(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The cursor stays on its entry, wherever that is now.
    pub fn renew(&mut self, entries: Vec<Entry>) {
        let id = self.chosen().map(|entry| entry.id.clone());
        self.entries = entries;
        let place = id.and_then(|id| self.place(&id));
        self.cursor = place.unwrap_or(0);
    }

    fn found(&self) -> Vec<&Entry> {
        let search = self.search.text().trim().to_lowercase();
        let entries = self.entries.iter();
        entries
            .filter(|entry| {
                let texts = [&entry.name, &entry.note];
                texts
                    .iter()
                    .any(|text| text.to_lowercase().contains(&search))
            })
            .collect()
    }

    pub fn chosen(&self) -> Option<&Entry> {
        self.found().get(self.cursor).copied()
    }

    fn place(&self, id: &str) -> Option<usize> {
        self.found().iter().position(|entry| entry.id == id)
    }

    /// Whether there is such an entry.
    pub fn choose(&mut self, id: &str) -> bool {
        let place = self.place(id);
        self.cursor = place.unwrap_or(self.cursor);
        place.is_some()
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Down => {
                let last = self.found().len().saturating_sub(1);
                self.cursor = (self.cursor + 1).min(last);
            }
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            _ => {
                let before = self.search.text().to_string();
                self.search.on_key(key);
                if self.search.text() != before {
                    self.cursor = 0;
                }
            }
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        self.search.insert(text);
        self.cursor = 0;
    }

    pub fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.search.point(text, limit, column);
    }

    /// The search, a blank line and the entries.
    pub fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let row = Constraint::Length(1);
        let [search, _, list] = Layout::vertical([row, row, Constraint::Fill(1)]).areas(area);
        draw_input(frame, search, SEARCH, &self.search, view);
        let found = self.found();
        if found.is_empty() {
            frame.render_widget(Line::styled(NOTHING_FOUND, view.theme.dim()), list);
            return;
        }
        let top = scrolled(&self.top, self.cursor, found.len(), list.height);
        let names = self.entries.iter().map(|entry| width(&entry.name));
        let names = names.max().unwrap_or(0).min(usize::from(list.width) / 2);
        let shown = found.iter().enumerate().skip(top);
        for ((index, entry), row) in shown.zip(list.rows()) {
            let text = if entry.note.is_empty() {
                entry.name.clone()
            } else {
                format!(
                    "{}{GAP}{}",
                    pad(&fit(&entry.name, names), names),
                    entry.note
                )
            };
            let line = row_line(&text, index == self.cursor, row.width, view.theme);
            frame.render_widget(line, row);
            view.hits.add(row, Target::Choice(entry.id.clone()));
        }
    }
}

/// The first row to show, so that the one with the cursor is among them.
pub fn scrolled(top: &Cell<usize>, cursor: usize, rows: usize, height: u16) -> usize {
    let visible = usize::from(height).clamp(1, rows.max(1));
    let lowest = (cursor + 1).saturating_sub(visible);
    let highest = cursor.min(rows.saturating_sub(visible)).max(lowest);
    let now = top.get().clamp(lowest, highest);
    top.set(now);
    now
}

/// With a mark in front if the cursor is on it.
pub fn row_line(text: &str, has_cursor: bool, columns: u16, theme: Theme) -> Line<'static> {
    let text = fit(text, usize::from(columns).saturating_sub(GAP.len()));
    if !has_cursor {
        return Line::raw(format!("{GAP}{text}"));
    }
    Line::from(vec![
        Span::styled(CURSOR, theme.key()),
        " ".into(),
        Span::styled(text, theme.selected()),
    ])
}

/// A text with the cursor in it, behind its name.
pub fn draw_input(frame: &mut Frame, row: Rect, name: &str, input: &Input, view: &View) {
    // The cursor behind the text needs a column too.
    let limit = usize::from(row.width).saturating_sub(width(name) + 1);
    let (before, after) = input.visible(limit);
    let line = Line::from(vec![
        Span::styled(name.to_string(), view.theme.key()),
        Span::raw(format!("{before}{after}")),
    ]);
    frame.render_widget(line, row);
    let column = u16::try_from(width(name) + width(before)).unwrap_or(0);
    frame.set_cursor_position(Position::new(row.x + column, row.y));
    let text = Target::Input {
        text: input.text().into(),
        limit,
    };
    view.hits
        .add_row(row, [(width(name), None), (limit + 1, Some(text))]);
}
