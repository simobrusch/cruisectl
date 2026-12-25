//! What a workflow asks for, and what the user has said.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::list::{CURSOR, draw_input, row_line, scrolled};
use crate::domain::{Input as Ask, InputKind};
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, fit, pad, width};

const NOTHING: &str = "It asks for nothing.";
/// Stands for a choice that was not made.
const NO_CHOICE: &str = "(nothing chosen)";
const GAP: &str = "  ";

#[derive(Debug)]
enum Value {
    /// The default, which can't be shown as it is and so goes out unseen by the
    /// cursor. Whoever types something replaces it.
    Default,
    Text(Input),
    Yes(bool),
    /// The place among the options.
    Choice(Option<usize>),
}

#[derive(Debug)]
struct Field {
    ask: Ask,
    value: Value,
}

impl Field {
    fn new(ask: Ask) -> Self {
        let default = ask.default.as_ref();
        let value = match &ask.kind {
            InputKind::Yes => {
                let is_yes = |raw: &str| raw.trim().eq_ignore_ascii_case("true");
                Value::Yes(default.is_some_and(|default| is_yes(&default.raw)))
            }
            InputKind::Choice(options) => Value::Choice(default.and_then(|default| {
                let mut options = options.iter();
                options.position(|option| option.raw == default.raw)
            })),
            InputKind::Text | InputKind::Number | InputKind::Environment => match default {
                Some(default) if default.raw != default.shown || default.raw.contains('\n') => {
                    Value::Default
                }
                default => {
                    let mut input = Input::default();
                    input.set(default.map_or_else(String::new, |default| default.raw.clone()));
                    Value::Text(input)
                }
            },
        };
        Self { ask, value }
    }

    fn is_same(&self, ask: &Ask) -> bool {
        self.ask.name == ask.name && self.ask.kind == ask.kind && self.ask.default == ask.default
    }

    /// Also if its default is none of its options, because nobody knows what GitHub
    /// does with that.
    fn has_to_be_filled(&self) -> bool {
        let has_odd_default = match (&self.ask.kind, &self.ask.default) {
            (InputKind::Choice(options), Some(default)) => {
                !options.iter().any(|option| option.raw == default.raw)
            }
            _ => false,
        };
        self.ask.required || has_odd_default
    }

    /// The next value, or the one before. A choice can be taken back only if GitHub
    /// wouldn't put a default in its place.
    fn turn(&mut self, forward: bool) {
        match &mut self.value {
            Value::Yes(yes) => *yes = !*yes,
            Value::Choice(at) => {
                let InputKind::Choice(options) = &self.ask.kind else {
                    return;
                };
                let can_be_none = !self.ask.required && self.ask.default.is_none();
                let last = options.len().checked_sub(1);
                *at = match (*at, forward) {
                    (None, true) => last.map(|_| 0),
                    (Some(at), true) if Some(at) >= last => (!can_be_none).then_some(0),
                    (Some(at), true) => Some(at + 1),
                    (Some(0), false) if can_be_none => None,
                    (Some(0) | None, false) => last,
                    (Some(at), false) => Some(at - 1),
                };
            }
            Value::Default | Value::Text(_) => {}
        }
    }

    fn is_text(&self) -> bool {
        matches!(self.value, Value::Text(_) | Value::Default)
    }

    /// The text that is being typed, which replaces a default that can't be shown.
    fn typed(&mut self) -> Option<&mut Input> {
        if matches!(self.value, Value::Default) {
            self.value = Value::Text(Input::default());
        }
        match &mut self.value {
            Value::Text(input) => Some(input),
            _ => None,
        }
    }

    fn shown(&self) -> String {
        match (&self.value, &self.ask.kind) {
            (Value::Default, _) => {
                let default = self.ask.default.as_ref();
                let shown = default.map_or("", |default| default.shown.as_str());
                let words: Vec<_> = shown.split_whitespace().collect();
                clean(&words.join(" "))
            }
            (Value::Text(input), _) => clean(input.text()),
            (Value::Yes(yes), _) => if *yes { "yes" } else { "no" }.into(),
            (Value::Choice(Some(at)), InputKind::Choice(options)) => options
                .get(*at)
                .map_or_else(String::new, |option| clean(&option.shown)),
            (Value::Choice(_), _) => NO_CHOICE.into(),
        }
    }

    /// What GitHub gets, or nothing at all. The error says what to do first.
    fn sent(&self) -> Result<Option<String>, String> {
        let name = clean(&self.ask.name);
        let default = self.ask.default.as_ref();
        let text = match (&self.value, &self.ask.kind) {
            (Value::Yes(yes), _) => return Ok(Some(yes.to_string())),
            (Value::Choice(at), InputKind::Choice(options)) => {
                let option = at.and_then(|at| options.get(at));
                if option.is_none() && self.has_to_be_filled() {
                    return Err(format!("Choose a value for \"{name}\" first."));
                }
                return Ok(option.map(|option| option.raw.clone()));
            }
            (Value::Choice(_), _) => return Ok(None),
            (Value::Default, _) => default.map_or("", |default| default.raw.as_str()),
            (Value::Text(input), _) => input.text(),
        };
        if text.trim().is_empty() {
            if self.ask.required {
                return Err(format!("Fill in \"{name}\" first."));
            }
            // Without a word about it, GitHub would take the default.
            return Ok(default.map(|_| String::new()));
        }
        if self.ask.kind != InputKind::Number {
            return Ok(Some(text.into()));
        }
        let number = text.trim();
        if number.parse::<f64>().is_ok_and(f64::is_finite) {
            return Ok(Some(number.into()));
        }
        Err(format!("\"{name}\" has to be a number."))
    }

    /// What the workflow says about it, and what it takes.
    fn about(&self) -> String {
        let takes = match self.ask.kind {
            InputKind::Number => "A number.",
            InputKind::Environment => "The name of an environment, as GitHub has it.",
            InputKind::Text | InputKind::Yes | InputKind::Choice(_) => "",
        };
        let needed = if self.has_to_be_filled() {
            "It has to be filled in."
        } else {
            ""
        };
        let about = clean(self.ask.about.trim());
        let end = if about.is_empty() || about.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        // A long text is cut at its end.
        let parts = [needed, takes, &format!("{about}{end}")];
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(" ")
    }
}

/// What GitHub gets.
#[derive(Debug, Default)]
pub struct Sent {
    pub values: Vec<(String, String)>,
    /// The inputs that aren't sent.
    pub unset: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Values {
    fields: Vec<Field>,
    cursor: usize,
    top: Cell<usize>,
}

impl Values {
    /// Takes over what was already said about the same inputs.
    pub fn renew(&mut self, asks: &[Ask]) {
        let name = self.fields.get(self.cursor);
        let name = name.map(|field| field.ask.name.clone());
        let mut old = std::mem::take(&mut self.fields);
        let field = |ask: &Ask| match old.iter().position(|field| field.is_same(ask)) {
            Some(at) => Field {
                ask: ask.clone(),
                ..old.swap_remove(at)
            },
            None => Field::new(ask.clone()),
        };
        self.fields = asks.iter().map(field).collect();
        let place = name.and_then(|name| self.place(&name));
        self.cursor = place.unwrap_or(0);
    }

    fn place(&self, name: &str) -> Option<usize> {
        let mut fields = self.fields.iter();
        fields.position(|field| field.ask.name == name)
    }

    /// All of them, and the names of those without one. Or what is missing, and the
    /// cursor goes there.
    pub fn sent(&mut self) -> Result<Sent, String> {
        let mut sent = Sent::default();
        for (index, field) in self.fields.iter().enumerate() {
            let name = field.ask.name.clone();
            match field.sent() {
                Ok(Some(value)) => sent.values.push((name, value)),
                Ok(None) => sent.unset.push(name),
                Err(why) => {
                    self.cursor = index;
                    return Err(why);
                }
            }
        }
        Ok(sent)
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Whether the cursor is on something that has only a few values.
    pub fn turns(&self) -> bool {
        let field = self.fields.get(self.cursor);
        field.is_some_and(|field| !field.is_text())
    }

    /// About the input under the cursor.
    pub fn about(&self) -> String {
        let field = self.fields.get(self.cursor);
        field.map_or_else(String::new, Field::about)
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let last = self.fields.len().saturating_sub(1);
        let turns = self.turns();
        match key.code {
            KeyCode::Down | KeyCode::Tab => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Up | KeyCode::BackTab => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right | KeyCode::Char(' ') if turns => self.turn(true),
            KeyCode::Left if turns => self.turn(false),
            KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Left | KeyCode::Right => {
                // A shortcut or an arrow is no text of the user.
                let mut probe = Input::default();
                probe.on_key(key);
                let changes = !probe.text().is_empty() || key.code == KeyCode::Backspace;
                if let Some(field) = self.fields.get_mut(self.cursor)
                    && (changes || matches!(field.value, Value::Text(_)))
                    && let Some(text) = field.typed()
                {
                    text.on_key(key);
                }
            }
            _ => {}
        }
    }

    fn turn(&mut self, forward: bool) {
        if let Some(field) = self.fields.get_mut(self.cursor) {
            field.turn(forward);
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        let field = self.fields.get_mut(self.cursor);
        if let Some(input) = field.and_then(Field::typed) {
            input.insert(text);
        }
    }

    pub fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        let field = self.fields.get_mut(self.cursor);
        if let Some(Value::Text(input)) = field.map(|field| &mut field.value) {
            input.point(text, limit, column);
        }
    }

    /// A click on a row chooses it, and another one its next value.
    pub fn on_choice(&mut self, name: &str) {
        let Some(place) = self.place(name) else {
            return;
        };
        if self.cursor == place {
            self.turn(true);
        }
        self.cursor = place;
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        if self.fields.is_empty() {
            frame.render_widget(Line::styled(NOTHING, view.theme.dim()), area);
            return;
        }
        let names = self.fields.iter().map(|field| clean(&field.ask.name));
        let widest = names.map(|name| width(&name)).max().unwrap_or(0);
        let widest = widest.min(usize::from(area.width) / 3);
        let top = scrolled(&self.top, self.cursor, self.fields.len(), area.height);
        let shown = self.fields.iter().enumerate().skip(top);
        for ((index, field), row) in shown.zip(area.rows()) {
            let name = pad(&fit(&clean(&field.ask.name), widest), widest);
            let has_cursor = index == self.cursor;
            if let (Value::Text(input), true) = (&field.value, has_cursor) {
                draw_input(frame, row, &format!("{CURSOR} {name}{GAP}"), input, view);
                continue;
            }
            let text = format!("{name}{GAP}{}", field.shown());
            let line = row_line(&text, has_cursor, row.width, view.theme);
            frame.render_widget(line, row);
            view.hits.add(row, Target::Choice(field.ask.name.clone()));
        }
    }
}
