//! How the form for a comment looks.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::{PostSheet, SPENT, STARTED, TEXT};
use crate::domain::{PostKind, plain, readers};
use crate::ui::app::{Hint, place};
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::screens::new_story::draw_frame;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, pad, width, wrap};
use crate::ui::theme::Theme;

const CURSOR: &str = "▌";
/// Columns for the names of the rows, with the cursor.
const LABELS: usize = 16;
/// Rows of the comment that is answered.
const MOST_QUOTED: usize = 3;
const MOST_NOTES: usize = 4;
/// The text gets at least this many rows.
const LEAST_TEXT: u16 = 3;

impl PostSheet {
    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, hits: &Hits) {
        let inside = draw_frame(
            frame,
            body,
            theme,
            &title(&self.page.key.0, &self.page.kind),
        );
        hits.add(inside, Target::Pane(Pane::Dialog));
        let columns = usize::from(inside.width);
        let (above, notes) = (self.above(columns, theme), self.notes(columns, theme));
        let height = |lines: &[Line]| u16::try_from(lines.len()).unwrap_or(0);
        let [top, rows, text, _, below, keys] = Layout::vertical([
            Constraint::Length(height(&above) + 1),
            Constraint::Length(if self.is_time() { 3 } else { 0 }),
            Constraint::Min(LEAST_TEXT),
            Constraint::Length(u16::from(!notes.is_empty())),
            Constraint::Length(height(&notes)),
            Constraint::Length(1),
        ])
        .areas(inside);
        frame.render_widget(Paragraph::new(above), top);
        if self.is_time() {
            self.draw_line(frame, rows, (SPENT, "Time spent", &self.spent), theme, hits);
            self.draw_line(
                frame,
                rows,
                (STARTED, "Started", &self.started),
                theme,
                hits,
            );
            self.draw_label(frame, rows, theme);
        }
        frame.render_widget(Paragraph::new(notes), below);
        let hints = self.hints();
        let line: Line = hints.iter().flat_map(|hint| hint.draw(theme)).collect();
        frame.render_widget(line, keys);
        place(hits, keys, &hints);
        self.draw_text(frame, text, theme, hits);
    }

    /// What is answered, and who will see this.
    fn above(&self, columns: usize, theme: Theme) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if let Some(other) = &self.page.form.answered {
            let text = clean(&format!("{}: {}", other.author.name, plain(&other.text)));
            let rows = wrap(&text, columns.saturating_sub(2));
            let is_cut = rows.len() > MOST_QUOTED;
            for (at, row) in rows.into_iter().take(MOST_QUOTED).enumerate() {
                let more = if is_cut && at + 1 == MOST_QUOTED {
                    " …"
                } else {
                    ""
                };
                let row = fit(&format!("│ {row}{more}"), columns);
                lines.push(Line::styled(row, theme.dim()));
            }
        }
        let audience = self.page.form.audience.as_ref();
        let who = clean(&format!("Who sees it: {}", readers(audience)));
        let style = if audience.is_some() {
            theme.warning()
        } else {
            theme.dim()
        };
        lines.push(Line::styled(fit(&who, columns), style));
        if self.is_time() {
            let text = "The remaining estimate goes down by the same time.";
            lines.push(Line::styled(fit(text, columns), theme.dim()));
        }
        lines
    }

    fn draw_line(
        &self,
        frame: &mut Frame,
        rows: Rect,
        (at, label, line): (usize, &str, &Input),
        theme: Theme,
        hits: &Hits,
    ) {
        let Some(area) = rows.rows().nth(at) else {
            return;
        };
        let is_here = self.focus == at;
        let (sign, style) = if is_here {
            (CURSOR, theme.selected())
        } else {
            (" ", theme.dim())
        };
        let limit = usize::from(area.width).saturating_sub(LABELS + 1);
        let (before, after) = line.visible(limit);
        let shown = if is_here {
            format!("{before}{after}")
        } else {
            fit(&clean(line.text()), limit)
        };
        let text = Line::from(vec![
            Span::styled(sign, theme.key()),
            Span::styled(pad(label, LABELS - 2), style),
            Span::raw(" "),
            Span::raw(shown),
        ]);
        frame.render_widget(text, area);
        let start = area.x + u16::try_from(LABELS).unwrap_or(0);
        if is_here {
            let column = u16::try_from(width(before)).unwrap_or(0);
            frame.set_cursor_position(Position::new(start + column, area.y));
        }
        hits.add(area, Target::Field { row: at, limit: 0 });
        let value = Rect { x: start, ..area }.intersection(area);
        hits.add(value, Target::Field { row: at, limit });
    }

    fn draw_label(&self, frame: &mut Frame, rows: Rect, theme: Theme) {
        let (sign, style) = if self.focus == TEXT {
            (CURSOR, theme.selected())
        } else {
            (" ", theme.dim())
        };
        if let Some(area) = rows.rows().nth(TEXT) {
            let label = Span::styled("Comment, if you like", style);
            frame.render_widget(
                Line::from(vec![Span::styled(sign, theme.key()), label]),
                area,
            );
        }
    }

    fn draw_text(&self, frame: &mut Frame, area: Rect, theme: Theme, hits: &Hits) {
        // The cursor behind the last letter needs a column too.
        let columns = usize::from(area.width).saturating_sub(1);
        let visible = self.text.view(columns, usize::from(area.height));
        let rows = self.text.rows();
        hits.add(
            area,
            Target::Field {
                row: TEXT + rows.len() - 1,
                limit: columns,
            },
        );
        if self.text.text().is_empty() {
            let hint = "Markdown. Type @ to mention somebody.";
            frame.render_widget(Line::styled(fit(hint, columns), theme.dim()), area);
        }
        for (at, line) in visible.clone().zip(area.rows()) {
            frame.render_widget(Line::raw(self.text.shown(&rows[at])), line);
            let row = TEXT + at;
            hits.add(
                line,
                Target::Field {
                    row,
                    limit: columns,
                },
            );
        }
        if self.focus != TEXT {
            return;
        }
        let place = self.text.place();
        let to_u16 = |number: usize| u16::try_from(number).unwrap_or(0);
        let y = area.y + to_u16(place.row.saturating_sub(visible.start));
        let x = (area.x + to_u16(place.column)).min(area.right().saturating_sub(1));
        frame.set_cursor_position(Position::new(x, y));
        self.draw_names(frame, area, (x, y), theme, hits);
    }

    /// Under the cursor, or above it at the end of the text.
    fn draw_names(
        &self,
        frame: &mut Frame,
        area: Rect,
        (x, y): (u16, u16),
        theme: Theme,
        hits: &Hits,
    ) {
        let Some(names) = self.names() else {
            return;
        };
        let has_letters = self.text.before_cursor().len() > names.start + 1;
        let here = self.offered.or(has_letters.then_some(0));
        let shown = names.people.iter().map(|person| clean(&person.name));
        let shown: Vec<String> = shown.collect();
        let longest = shown.iter().map(|name| width(name)).max().unwrap_or(0) + 2;
        let columns = u16::try_from(longest).unwrap_or(area.width).min(area.width);
        let rows = u16::try_from(shown.len()).unwrap_or(1);
        let below = area.bottom().saturating_sub(y + 1);
        let top = if below >= rows {
            y + 1
        } else {
            y.saturating_sub(rows)
        };
        let left = x.min(area.right().saturating_sub(columns));
        let list = Rect::new(left, top, columns, rows);
        frame.render_widget(Clear, list);
        for (at, ((name, person), row)) in
            shown.iter().zip(&names.people).zip(list.rows()).enumerate()
        {
            let is_here = here == Some(at);
            let (sign, style) = if is_here {
                (CURSOR, theme.selected())
            } else {
                (" ", theme.key())
            };
            let name = pad(name, usize::from(columns).saturating_sub(1));
            let line = vec![Span::styled(sign, theme.key()), Span::styled(name, style)];
            frame.render_widget(Line::from(line), row);
            hits.add(row, Target::Choice(person.id.clone()));
        }
    }

    /// The most important ones first, since the last ones may have no room.
    fn notes(&self, columns: usize, theme: Theme) -> Vec<Line<'static>> {
        let bad = self.problem.iter().map(|text| (text, theme.danger()));
        let news = self.page.form.notes.iter().map(|x| (x, theme.warning()));
        let rows = bad.chain(news).flat_map(|(text, style)| {
            let rows = text.lines().flat_map(|line| wrap(&clean(line), columns));
            rows.map(move |row| Line::styled(row, style))
        });
        rows.take(MOST_NOTES).collect()
    }

    fn hints(&self) -> Vec<Hint> {
        let ctrl = |keys: &str, what, c| {
            let event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            Hint::new(keys, what, Target::Key(event))
        };
        let send = match self.page.kind {
            PostKind::Time => "Log it",
            PostKind::Edit(_) => "Change it",
            PostKind::Comment | PostKind::Reply(_) => "Send",
        };
        let main = if self.is_alone {
            ctrl("Ctrl+r", "Restart", 'r')
        } else {
            ctrl("Ctrl+s", send, 's')
        };
        let next = Hint::new("Tab", "Next", Target::key(KeyCode::Tab));
        let close = Hint::new("Esc", "Close", Target::key(KeyCode::Esc));
        let others = [
            main,
            ctrl("Ctrl+e", "Editor", 'e'),
            close,
            ctrl("Ctrl+x", "Throw away", 'x'),
        ];
        let next = self.is_time().then_some(next);
        next.into_iter().chain(others).collect()
    }
}

/// Such as `Comment on PAY-142`.
pub(in crate::ui) fn title(key: &str, kind: &PostKind) -> String {
    let key = clean(key);
    match kind {
        PostKind::Comment => format!("Comment on {key}"),
        PostKind::Reply(_) => format!("Answer on {key}"),
        PostKind::Edit(_) => format!("Edit your comment on {key}"),
        PostKind::Time => format!("Log time on {key}"),
    }
}
