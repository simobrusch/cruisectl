//! One thing to answer: its question, and the list or the text for it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::list::List;
use crate::ui::app::dialogs::SKIP;
use crate::ui::app::hints::{Hint, place};
use crate::ui::app::keys::is_plain;
use crate::ui::app::questions::{AROUND, INNER, draw_box};
use crate::ui::app::shown::Shown;
use crate::ui::hits::{Hits, Pane, Target};
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, width, wrap};
use crate::ui::theme::Theme;

/// The rows for the question. The list below needs the others.
const MOST_ROWS: usize = 4;
/// Before a text to type, and the columns for the text with its cursor.
const SIGN: &str = "> ";
const VISIBLE: usize = INNER - 3;
const EMPTY: &str = "! Please type something.";

/// One thing to answer.
#[derive(Debug)]
pub(in crate::ui::app) struct Page {
    pub asks: Asks,
    pub title: &'static str,
    question: String,
    pub entry: Entry,
    /// How many rows of the question are shown.
    most_rows: usize,
    /// Nothing counts before.
    pub shown: Shown,
}

#[derive(Debug)]
pub(in crate::ui::app) enum Asks {
    Way,
    /// For the field with this ID.
    Field(String),
}

#[derive(Debug)]
pub(in crate::ui::app) enum Entry {
    List(List),
    /// `is_missing` after `Enter` without a text.
    Text {
        input: Input,
        is_missing: bool,
    },
}

impl Page {
    pub fn new(asks: Asks, title: &'static str, question: &str, entry: Entry) -> Self {
        Self {
            asks,
            title,
            question: clean(question.trim()),
            entry,
            most_rows: MOST_ROWS,
            shown: Shown::default(),
        }
    }

    /// With all of the question, as far as the box has room for it.
    pub fn whole(self) -> Self {
        Self {
            most_rows: usize::MAX,
            ..self
        }
    }

    /// As if it was never shown.
    pub fn again(self) -> Self {
        Self {
            shown: Shown::default(),
            ..self
        }
    }

    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        title: &str,
        hints: &[Hint],
    ) -> Rect {
        let mut lines = self.question_rows();
        lines.push(Line::default());
        let above = lines.len();
        let room = usize::from(body.height.saturating_sub(AROUND)).saturating_sub(above);
        let mut foot = String::new();
        let mut cursor = None;
        match &self.entry {
            Entry::List(list) => {
                lines.extend(list.lines(room, theme));
                foot = list.position();
            }
            Entry::Text { input, is_missing } => {
                let (before, after) = input.visible(VISIBLE);
                cursor = Some(2 + width(before));
                let sign = Span::styled(SIGN, theme.key());
                lines.push(Line::from(vec![
                    sign,
                    Span::raw(format!("{before}{after}")),
                ]));
                if *is_missing {
                    lines.push(Line::styled(EMPTY, theme.warning()));
                }
            }
        }
        lines.push(Line::default());
        lines.push(hints.iter().flat_map(|hint| hint.draw(theme)).collect());
        let inside = draw_box(frame, body, theme, title, &foot, lines);
        if let Some(column) = cursor {
            let [x, y] = [column, above].map(|cells| u16::try_from(cells).unwrap_or(0));
            frame.set_cursor_position(Position::new(inside.x + x, inside.y + y));
        }
        inside
    }

    /// Makes clickable what was drawn inside of the box.
    pub fn place(&self, hits: &Hits, inside: Rect, hints: &[Hint]) {
        hits.add(inside, Target::Pane(Pane::Dialog));
        let entry = inside.rows().skip(self.question_rows().len() + 1);
        match &self.entry {
            Entry::List(list) => list.place(hits, entry.take(list.visible())),
            Entry::Text { input, .. } => {
                let text = Target::Input {
                    text: input.text().into(),
                    limit: VISIBLE,
                };
                let parts = [(width(SIGN), None), (INNER, Some(text))];
                entry
                    .take(1)
                    .for_each(|row| hits.add_row(row, parts.clone()));
            }
        }
        if let Some(row) = inside.rows().next_back() {
            place(hits, row, hints);
        }
    }

    /// A question that is too long ends with a sign for that.
    fn question_rows(&self) -> Vec<Line<'static>> {
        let mut rows = wrap(&self.question, INNER);
        if rows.len() > self.most_rows {
            rows.truncate(self.most_rows - 1);
            rows.push("…".into());
        }
        rows.into_iter().map(Line::raw).collect()
    }
}

impl Entry {
    pub fn text() -> Self {
        Self::Text {
            input: Input::default(),
            is_missing: false,
        }
    }

    /// The answer, once there is one.
    pub fn on_key(&mut self, event: KeyEvent) -> Option<String> {
        match self {
            Self::List(list) => list.on_key(event),
            Self::Text { input, is_missing } => {
                if event.code != KeyCode::Enter {
                    *is_missing = false;
                    input.on_key(event);
                    return None;
                }
                let text = input.text().trim();
                *is_missing = text.is_empty();
                (!*is_missing).then(|| text.to_string())
            }
        }
    }

    /// Whether this key would answer or say that something is missing.
    pub fn is_answer(&self, event: KeyEvent) -> bool {
        let is_digit = matches!(event.code, KeyCode::Char(c) if c.is_ascii_digit());
        event.code == KeyCode::Enter || (is_digit && matches!(self, Self::List(_)))
    }

    /// In a text, the usual key is a letter, and the other one deletes the text.
    pub fn is_skip(&self, event: KeyEvent) -> bool {
        match self {
            Self::List(_) => is_plain(event, SKIP),
            Self::Text { input, .. } => {
                let is_ctrl = event.modifiers == KeyModifiers::CONTROL;
                is_ctrl && event.code == KeyCode::Char(SKIP) && input.text().is_empty()
            }
        }
    }

    /// The keys that work now.
    pub fn hints(&self, is_undo: bool) -> Vec<Hint> {
        let key = |keys: &str, what, code| Hint::new(keys, what, Target::key(code));
        let (keys, skip) = match self {
            Self::List(list) => {
                let skip = key("u", "Skip", KeyCode::Char(SKIP));
                (list.hints(), Some(skip))
            }
            Self::Text { input, .. } => {
                let event = KeyEvent::new(KeyCode::Char(SKIP), KeyModifiers::CONTROL);
                let skip = Hint::new("Ctrl+u", "Skip", Target::Key(event));
                let skip = input.text().is_empty().then_some(skip);
                (vec![key("Enter", "Go on", KeyCode::Enter)], skip)
            }
        };
        let skip = skip.filter(|_| is_undo);
        let cancel = key("Esc", "Cancel", KeyCode::Esc);
        keys.into_iter().chain(skip).chain([cancel]).collect()
    }
}
