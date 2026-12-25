//! Several fields one below the other, of which one has the keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::post::Area;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, pad, width};

/// Before the number of a row of a long text, in what a click names. No line of text can
/// look like that. The name of a short text stands between two of them.
const ROW: char = '\n';
const GAP: &str = " > ";
/// Stands in an empty text.
const MARKDOWN: &str = "Markdown.";

pub const SEND: KeyEvent = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
pub const EDIT: KeyEvent = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL);

#[derive(Debug)]
enum Value {
    Line(Input),
    /// One of these, by its place.
    Choice(Vec<&'static str>, usize),
    /// Takes all the rows that are left, so it is always the last one.
    Text(Area),
}

#[derive(Debug)]
struct Field {
    name: &'static str,
    value: Value,
}

#[derive(Debug, Default)]
pub struct Fields {
    all: Vec<Field>,
    focus: usize,
}

impl Fields {
    #[must_use]
    pub fn line(self, name: &'static str, text: &str) -> Self {
        let mut input = Input::default();
        input.set(text.into());
        self.with(name, Value::Line(input))
    }

    #[must_use]
    pub fn choice(self, name: &'static str, options: Vec<&'static str>, chosen: usize) -> Self {
        self.with(name, Value::Choice(options, chosen))
    }

    #[must_use]
    pub fn long(self, name: &'static str, text: &str) -> Self {
        self.with(name, Value::Text(Area::new(text.into())))
    }

    fn with(mut self, name: &'static str, value: Value) -> Self {
        self.all.push(Field { name, value });
        self
    }

    /// The keys go to this one now.
    #[must_use]
    pub fn at(mut self, name: &str) -> Self {
        self.focus = self.place(name).unwrap_or(self.focus);
        self
    }

    fn place(&self, name: &str) -> Option<usize> {
        self.all.iter().position(|field| field.name == name)
    }

    /// Empty if there is no such text.
    pub fn text(&self, name: &str) -> &str {
        match self.place(name).map(|at| &self.all[at].value) {
            Some(Value::Line(input)) => input.text(),
            Some(Value::Text(area)) => area.text(),
            Some(Value::Choice(..)) | None => "",
        }
    }

    pub fn set(&mut self, name: &str, text: &str) {
        let Some(at) = self.place(name) else {
            return;
        };
        match &mut self.all[at].value {
            Value::Line(input) => input.set(text.into()),
            Value::Text(area) => *area = Area::new(text.into()),
            Value::Choice(..) => {}
        }
    }

    pub fn chosen(&self, name: &str) -> Option<usize> {
        match &self.all[self.place(name)?].value {
            Value::Choice(_, at) => Some(*at),
            _ => None,
        }
    }

    fn long_text(&mut self) -> Option<&mut Area> {
        self.all
            .iter_mut()
            .find_map(|field| match &mut field.value {
                Value::Text(area) => Some(area),
                _ => None,
            })
    }

    /// What the user's editor gets.
    pub fn to_edit(&self) -> Option<String> {
        self.all.iter().find_map(|field| match &field.value {
            Value::Text(area) => Some(area.text().into()),
            _ => None,
        })
    }

    /// What came back from it.
    pub fn edited(&mut self, text: String) {
        if let Some(area) = self.long_text() {
            *area = Area::new(text);
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let count = self.all.len().max(1);
        let Some(field) = self.all.get_mut(self.focus) else {
            return;
        };
        match (key.code, &mut field.value) {
            (KeyCode::Tab, _) => self.focus = (self.focus + 1) % count,
            (KeyCode::BackTab, _) => self.focus = (self.focus + count - 1) % count,
            (_, Value::Text(area)) => {
                // From its first row, the cursor goes on to the field above.
                if key.code == KeyCode::Up && area.place().row == 0 {
                    self.focus = self.focus.saturating_sub(1);
                } else {
                    area.on_key(key);
                }
            }
            (KeyCode::Down | KeyCode::Enter, _) => self.focus = (self.focus + 1).min(count - 1),
            (KeyCode::Up, _) => self.focus = self.focus.saturating_sub(1),
            (_, Value::Line(input)) => input.on_key(key),
            (KeyCode::Right | KeyCode::Char(' '), Value::Choice(options, at)) => {
                *at = (*at + 1) % options.len().max(1);
            }
            (KeyCode::Left, Value::Choice(options, at)) => {
                *at = (*at + options.len().max(1) - 1) % options.len().max(1);
            }
            (_, Value::Choice(..)) => {}
        }
    }

    /// `false` if the option isn't here.
    pub fn on_choice(&mut self, id: &str) -> bool {
        let named = self.all.iter_mut().enumerate();
        for (place, field) in named {
            if let Value::Choice(options, at) = &mut field.value {
                let found = options
                    .iter()
                    .position(|option| option_id(field.name, option) == id);
                if let Some(found) = found {
                    *at = found;
                    self.focus = place;
                    return true;
                }
            }
        }
        false
    }

    pub fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        let row = text.strip_prefix(ROW).and_then(|row| row.parse().ok());
        for (place, field) in self.all.iter_mut().enumerate() {
            match (&mut field.value, row) {
                (Value::Text(area), Some(row)) => area.point(row, column),
                (Value::Line(input), None) if line_id(field.name, input.text()) == text => {
                    let text = input.text().to_string();
                    input.point(&text, limit, column);
                }
                _ => continue,
            }
            self.focus = place;
            return;
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        match self.all.get_mut(self.focus).map(|field| &mut field.value) {
            Some(Value::Line(input)) => input.insert(text),
            Some(Value::Text(area)) => area.insert(text),
            Some(Value::Choice(..)) | None => {}
        }
    }

    /// The keys that work in all of them.
    pub fn hints(&self) -> Vec<Hint> {
        let is_choice = matches!(
            self.all.get(self.focus).map(|field| &field.value),
            Some(Value::Choice(..))
        );
        let hints = [
            (
                self.all.len() > 1,
                Hint::new("Tab", "Next", Target::key(KeyCode::Tab)),
            ),
            (
                is_choice,
                Hint::new("\u{2192}", "Change", Target::key(KeyCode::Right)),
            ),
            (
                self.to_edit().is_some(),
                Hint::new("Ctrl+e", "Editor", Target::Key(EDIT)),
            ),
        ];
        let hints = hints.into_iter().filter(|(works, _)| *works);
        hints.map(|(_, hint)| hint).collect()
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let is_long = |field: &&Field| matches!(field.value, Value::Text(_));
        let names = self.all.iter().filter(|field| !is_long(field));
        let names = names.map(|field| width(field.name)).max().unwrap_or(0);
        let mut rows = area.rows();
        for (place, field) in self.all.iter().enumerate() {
            let has_focus = place == self.focus;
            let style = if has_focus {
                view.theme.key()
            } else {
                view.theme.dim()
            };
            let name = Span::styled(format!("{}{GAP}", pad(field.name, names)), style);
            match &field.value {
                Value::Line(input) => {
                    let Some(row) = rows.next() else { return };
                    draw_line(frame, row, (field.name, name), input, has_focus, view);
                }
                Value::Choice(options, at) => {
                    let Some(row) = rows.next() else { return };
                    draw_choice(frame, row, name, (field.name, options, *at), view);
                }
                Value::Text(text) => {
                    // A blank row stands above it if there is anything else.
                    let above = u16::from(place > 0);
                    let used = u16::try_from(place).unwrap_or(0) + above;
                    let left = Rect {
                        y: area.y + used.min(area.height),
                        height: area.height.saturating_sub(used),
                        ..area
                    };
                    draw_text(frame, left, text, has_focus, view);
                    return;
                }
            }
        }
    }
}

fn option_id(name: &str, option: &str) -> String {
    format!("{name}: {option}")
}

/// Two short texts can be the same.
fn line_id(name: &str, text: &str) -> String {
    format!("{ROW}{name}{ROW}{text}")
}

fn draw_line(
    frame: &mut Frame,
    row: Rect,
    (of, name): (&str, Span<'static>),
    input: &Input,
    has_focus: bool,
    view: &View,
) {
    // The cursor behind the text needs a column too.
    let used = name.width();
    let limit = usize::from(row.width).saturating_sub(used + 1);
    let (before, after) = input.visible(limit);
    let column = to_u16(used + width(before));
    let line = Line::from(vec![name, Span::raw(format!("{before}{after}"))]);
    frame.render_widget(line, row);
    if has_focus {
        frame.set_cursor_position(Position::new(row.x + column, row.y));
    }
    let text = Target::Input {
        text: line_id(of, input.text()),
        limit,
    };
    view.hits
        .add_row(row, [(used, None), (limit + 1, Some(text))]);
}

fn draw_choice(
    frame: &mut Frame,
    row: Rect,
    name: Span<'static>,
    (of, options, at): (&str, &[&'static str], usize),
    view: &View,
) {
    const BETWEEN: &str = "   ";
    let mut parts = vec![(name.width(), None)];
    let mut line = vec![name];
    for (place, option) in options.iter().enumerate() {
        let is_chosen = place == at;
        // Also without colors.
        let text = if is_chosen {
            format!("[{option}]")
        } else {
            format!(" {option} ")
        };
        let target = Target::Choice(option_id(of, option));
        parts.extend([(width(&text), Some(target)), (BETWEEN.len(), None)]);
        line.push(if is_chosen {
            Span::styled(text, view.theme.selected())
        } else {
            Span::raw(text)
        });
        line.push(BETWEEN.into());
    }
    frame.render_widget(Line::from(line), row);
    view.hits.add_row(row, parts);
}

fn draw_text(frame: &mut Frame, area: Rect, text: &Area, has_focus: bool, view: &View) {
    if area.is_empty() {
        return;
    }
    // The cursor behind the last letter needs a column too.
    let columns = usize::from(area.width).saturating_sub(1);
    let visible = text.view(columns, usize::from(area.height));
    let rows = text.rows();
    let row_at = |row: usize| Target::Input {
        text: format!("{ROW}{row}"),
        limit: columns,
    };
    view.hits.add(area, row_at(rows.len().saturating_sub(1)));
    if text.text().is_empty() {
        let line = Line::styled(fit(MARKDOWN, columns), view.theme.dim());
        frame.render_widget(line, area);
    }
    for (at, row) in visible.clone().zip(area.rows()) {
        frame.render_widget(Line::raw(text.shown(&rows[at])), row);
        view.hits.add(row, row_at(at));
    }
    if has_focus {
        let place = text.place();
        let y = area.y + to_u16(place.row.saturating_sub(visible.start));
        let x = (area.x + to_u16(place.column)).min(area.right().saturating_sub(1));
        frame.set_cursor_position(Position::new(x, y));
    }
}

fn to_u16(number: usize) -> u16 {
    u16::try_from(number).unwrap_or(0)
}

/// So many letters of a commit are enough to tell it from others.
pub fn short(head: &crate::domain::Sha) -> String {
    clean(&head.0).chars().take(7).collect()
}

/// A text of others in one row, with a sign at the end if it is longer.
pub fn one_row(text: &str, columns: usize) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    fit(&clean(&words.join(" ")), columns)
}
