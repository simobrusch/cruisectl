//! How the form looks: its rows, the start of the description, what the user
//! should know, and the keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph};

use super::rows::{Entry, Row};
use super::{Form, Slot};
use crate::domain::BAR;
use crate::ui::app::{AROUND, Hint, draw_box, place};
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::text::{clean, fit, pad, width, wrap_quoted};
use crate::ui::theme::Theme;

const CURSOR: &str = "▌";
/// Columns for the names of the rows, with the cursor and a gap.
const LABELS: u16 = 18;
/// Behind a value that can't be changed.
const LOCKED: &str = " (locked)";
const MOST_NOTES: usize = 4;
/// The rows of the form get at least this many.
const LEAST_ROWS: u16 = 5;

impl Form {
    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, waiting: usize, hits: &Hits) {
        let inside = draw_frame(frame, body, theme, &self.title(waiting));
        hits.add(inside, Target::Pane(Pane::Dialog));
        let notes = self.notes(usize::from(inside.width), theme);
        let notes_height = u16::try_from(notes.len()).unwrap_or(0);
        let [rows, _, below, keys] = Layout::vertical([
            Constraint::Min(LEAST_ROWS),
            Constraint::Length(u16::from(notes_height > 0)),
            Constraint::Length(notes_height),
            Constraint::Length(1),
        ])
        .areas(inside);
        self.draw_rows(frame, rows, theme, hits);
        frame.render_widget(Paragraph::new(notes), below);
        let hints = self.hints();
        let line: Line = hints.iter().flat_map(|hint| hint.draw(theme)).collect();
        frame.render_widget(line, keys);
        place(hits, keys, &hints);
        self.draw_picker(frame, body, theme, hits);
    }

    fn title(&self, waiting: usize) -> String {
        let title = match &self.page.edit {
            Some(edit) => format!("Edit {}", clean(&edit.key.0)),
            None => format!("New story in {}", clean(&self.page.form.project)),
        };
        match waiting {
            0 => title,
            more => format!("{title} ({more} more)"),
        }
    }

    fn draw_rows(&self, frame: &mut Frame, area: Rect, theme: Theme, hits: &Hits) {
        let height = usize::from(area.height);
        let last = self.rows.len().saturating_sub(height);
        let top = self.top.get().clamp(
            (self.focus + 1).saturating_sub(height),
            self.focus
                .min(last)
                .max((self.focus + 1).saturating_sub(height)),
        );
        self.top.set(top);
        let shown = self.rows.iter().enumerate().skip(top);
        for ((at, row), line) in shown.zip(area.rows()) {
            self.draw_row(frame, line, at, row, theme, hits);
        }
        let used = u16::try_from(self.rows.len() - top).unwrap_or(area.height);
        if let Some(room) = area.height.checked_sub(used).filter(|room| *room > 1) {
            let free = Rect {
                y: area.y + used + 1,
                height: room - 1,
                ..area
            };
            self.draw_description(frame, free, theme, hits);
        }
    }

    fn draw_row(
        &self,
        frame: &mut Frame,
        area: Rect,
        at: usize,
        row: &Row,
        theme: Theme,
        hits: &Hits,
    ) {
        let is_here = at == self.focus;
        let [name, value] =
            Layout::horizontal([Constraint::Length(LABELS), Constraint::Fill(1)]).areas(area);
        let mark = if row.is_required() { "*" } else { "" };
        let room = usize::from(LABELS) - 3;
        let label = fit(&row.label(), room - mark.len()) + mark;
        let (sign, style) = if is_here {
            (CURSOR, theme.selected())
        } else {
            (" ", theme.dim())
        };
        let name_line = vec![
            Span::styled(sign, theme.key()),
            Span::styled(pad(&label, room), style),
        ];
        frame.render_widget(Line::from(name_line), name);
        let lock = if row.locked.is_some() { LOCKED } else { "" };
        let limit = usize::from(value.width).saturating_sub(1 + width(lock));
        let text = match &row.entry {
            Entry::Line(line) if is_here && lock.is_empty() => {
                let (before, after) = line.visible(limit);
                let column = u16::try_from(width(before)).unwrap_or(0);
                if self.picker.is_none() {
                    frame.set_cursor_position(Position::new(value.x + column, value.y));
                }
                Span::raw(format!("{before}{after}"))
            }
            Entry::Line(line) => Span::raw(fit(&clean(line.text()), limit)),
            Entry::Pick {
                options,
                picked,
                other,
            } => {
                let option = options.iter().find(|option| option.via == *picked);
                let label = option.map_or(other.as_str(), |option| &option.label);
                Span::raw(fit(&clean(label), limit))
            }
            Entry::Long(text) => Span::styled(fit(&size_of(text), limit), theme.dim()),
        };
        let text = [text, Span::styled(lock, theme.dim())];
        frame.render_widget(Line::from_iter(text), value);
        hits.add(area, Target::Field { row: at, limit: 0 });
        hits.add(value, Target::Field { row: at, limit });
    }

    /// The start of the description, as far as there is room.
    fn draw_description(&self, frame: &mut Frame, area: Rect, theme: Theme, hits: &Hits) {
        let text = self
            .rows
            .iter()
            .enumerate()
            .find_map(|(at, row)| match &row.entry {
                Entry::Long(text) if row.slot == Slot::Text => Some((at, text)),
                _ => None,
            });
        let Some((at, text)) = text else {
            return;
        };
        let columns = usize::from(area.width);
        let lines = text.lines().map(|line| {
            let line = fit(&clean(line), columns);
            Line::styled(line, theme.dim())
        });
        let lines: Vec<Line> = lines.take(usize::from(area.height)).collect();
        frame.render_widget(Paragraph::new(lines), area);
        hits.add(area, Target::Field { row: at, limit: 0 });
    }

    /// The most important ones first, since the last ones may have no room.
    fn notes(&self, columns: usize, theme: Theme) -> Vec<Line<'static>> {
        let mistakes = self.rows.iter().filter_map(Row::problem);
        let mistakes = mistakes.filter(|text| self.problem.as_ref() != Some(text));
        let bad = self.problem.iter().cloned().chain(mistakes);
        let similar = self.similar.join(", ");
        let similar = (!similar.is_empty()).then(|| format!("{BAR}Similar: {similar}"));
        let news = self.page.notes.iter().chain(&self.remarks).cloned();
        let locked = self.rows[self.focus].locked.iter().cloned();
        let bad = bad.map(|text| (text, theme.danger()));
        let bad = bad.chain(locked.map(|text| (text, theme.warning())));
        let similar = similar.map(|text| (text, theme.warning()));
        let news = news.map(|text| (text, theme.warning()));
        let all = bad.chain(similar).chain(news);
        let rows = all.flat_map(|(text, style)| {
            let lines = text.lines().map(clean);
            let rows = lines.flat_map(|line| wrap_quoted(&line, columns));
            let rows: Vec<String> = rows.collect();
            rows.into_iter().map(move |row| Line::styled(row, style))
        });
        rows.take(MOST_NOTES).collect()
    }

    /// The keys that work now.
    fn hints(&self) -> Vec<Hint> {
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let row = &self.rows[self.focus];
        let enter = match &row.entry {
            _ if row.is_closed() => "Browser",
            _ if row.locked.is_some() => "Open",
            Entry::Line(_) => "Go on",
            Entry::Pick { .. } => "Choose",
            Entry::Long(_) => "Write",
        };
        let main = if self.is_alone {
            ctrl("Ctrl+r", "Restart", 'r')
        } else {
            let what = if self.is_edit() { "Save" } else { "Create" };
            ctrl("Ctrl+s", what, 's')
        };
        vec![
            key("Tab", "Next", KeyCode::Tab),
            key("Enter", enter, KeyCode::Enter),
            main,
            key("Esc", "Close", KeyCode::Esc),
            ctrl("Ctrl+x", "Throw away", 'x'),
        ]
    }

    /// The options of the row in focus, over the form.
    fn draw_picker(&self, frame: &mut Frame, body: Rect, theme: Theme, hits: &Hits) {
        let Some(list) = &self.picker else {
            return;
        };
        let room = usize::from(body.height.saturating_sub(AROUND));
        let mut lines = list.lines(room, theme);
        let entries = lines.len();
        let mut hints = list.hints();
        hints.push(Hint::new("Esc", "Cancel", Target::key(KeyCode::Esc)));
        lines.push(Line::default());
        lines.push(hints.iter().flat_map(|hint| hint.draw(theme)).collect());
        let title = self.rows[self.focus].label();
        hits.add(body, Target::Nothing);
        let inside = draw_box(frame, body, theme, &title, &list.position(), lines);
        hits.add(inside, Target::Pane(Pane::Dialog));
        list.place(hits, inside.rows().take(entries));
        if let Some(row) = inside.rows().nth(entries + 1) {
            place(hits, row, &hints);
        }
    }
}

/// The frame of the form, as big as `body`. Returns the area inside.
pub(in crate::ui) fn draw_frame(frame: &mut Frame, body: Rect, theme: Theme, title: &str) -> Rect {
    let block = Block::bordered()
        .title(Span::styled(format!(" {title} "), theme.title()))
        .padding(Padding::horizontal(1));
    let inside = block.inner(body);
    frame.render_widget(Clear, body);
    frame.render_widget(block, body);
    inside
}

/// How much text there is, such as `12 lines`.
fn size_of(text: &str) -> String {
    match text.trim().lines().count() {
        0 => "nothing yet".into(),
        1 => "1 line".into(),
        lines => format!("{lines} lines"),
    }
}
