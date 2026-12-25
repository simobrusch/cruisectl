//! What all steps look like: a title, what there is to say, and the keys.

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Text};

use crate::ui::app::hints::{Hint, place};
use crate::ui::hits::{Pane, Target};
use crate::ui::screens::View;
use crate::ui::text::{fit, wrap};

/// So many rows a text of others can take. What the user fills in needs the room.
const MOST_ROWS: usize = 4;

pub struct Page<'a> {
    pub title: &'a str,
    pub about: &'a [String],
    /// Why it doesn't go on.
    pub problem: Option<&'a str>,
    pub hints: &'a [Hint],
}

pub fn hint(keys: &str, what: &'static str, code: KeyCode) -> Hint {
    Hint::new(keys, what, Target::key(code))
}

impl Page<'_> {
    /// Returns the part between the texts and the keys.
    pub fn draw(&self, frame: &mut Frame, area: Rect, view: &View) -> Rect {
        view.hits.add(area, Target::Pane(Pane::Dialog));
        let columns = usize::from(area.width);
        let about = self.about.iter().flat_map(|text| cut(text, columns));
        let about: Vec<Line> = about
            .map(|row| Line::styled(row, view.theme.dim()))
            .collect();
        let row = Constraint::Length(1);
        let about_rows = u16::try_from(about.len()).unwrap_or(u16::MAX);
        let rows = [
            row,
            Constraint::Length(about_rows),
            row,
            Constraint::Fill(1),
            row,
            row,
        ];
        let [title, text, _, inside, problem, keys] = Layout::vertical(rows).areas(area);
        frame.render_widget(
            Line::styled(fit(self.title, columns), view.theme.title()),
            title,
        );
        frame.render_widget(Text::from(about), text);
        if let Some(why) = self.problem {
            frame.render_widget(
                Line::styled(fit(why, columns), view.theme.warning()),
                problem,
            );
        }
        let line: Line = self
            .hints
            .iter()
            .flat_map(|hint| hint.draw(view.theme))
            .collect();
        frame.render_widget(line, keys);
        place(view.hits, keys, self.hints);
        inside
    }
}

/// The rows of a text, with a sign at the end if there are more.
fn cut(text: &str, columns: usize) -> Vec<String> {
    let mut rows = wrap(text, columns);
    if rows.len() > MOST_ROWS {
        rows.truncate(MOST_ROWS);
        if let Some(last) = rows.last_mut() {
            *last = fit(&format!("{last}\u{2026}"), columns);
        }
    }
    rows
}
