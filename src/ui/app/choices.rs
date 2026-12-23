//! A box that asks for what Jira needs to make a change: one of several ways,
//! or the values of some fields, one after another.

mod list;

use std::collections::VecDeque;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::dialogs::SKIP;
use super::frame::{Hint, draw_hint};
use super::keys::is_plain;
use super::questions::{AROUND, INNER, draw_box};
use super::shown::Shown;
use crate::domain::{Action, Choice, FieldAnswer, FieldAsk};
use crate::ui::screens::prompt::input::Input;
use crate::ui::text::{clean, width, wrap};
use crate::ui::theme::Theme;
use list::List;

/// The rows for the question. The list below needs the others.
const MOST_ROWS: usize = 4;
const EMPTY: &str = "! Please type something.";

/// What a key did to the box.
pub(super) enum Reaction {
    /// It is still open.
    Open,
    Cancelled {
        is_undo: bool,
    },
    /// Leave out this undo.
    Skipped(u64),
    /// Everything is answered: send this action again.
    Answered(u64, Action),
}

#[derive(Debug)]
pub(super) struct Choices {
    id: u64,
    /// With the answers so far.
    action: Action,
    /// The open page first, and those with an answer last. There is always one.
    pages: VecDeque<Page>,
    /// How many have no answer yet.
    open: usize,
}

/// One thing to answer.
#[derive(Debug)]
struct Page {
    asks: Asks,
    title: &'static str,
    question: String,
    entry: Entry,
    /// Nothing counts before.
    shown: Shown,
}

#[derive(Debug)]
enum Asks {
    Way,
    /// For the field with this ID.
    Field(String),
}

#[derive(Debug)]
enum Entry {
    List(List),
    /// `is_missing` after `Enter` without a text.
    Text {
        input: Input,
        is_missing: bool,
    },
}

impl Choices {
    /// `None` if there is nothing to choose from.
    pub fn way(id: u64, action: Action, question: &str, options: Vec<Choice>) -> Option<Self> {
        let list = List::new(options)?;
        let page = Page::new(Asks::Way, "Choose a way", question, Entry::List(list));
        Self::new(id, action, [page].into())
    }

    /// `None` if no field is named.
    pub fn fields(id: u64, action: Action, fields: Vec<FieldAsk>) -> Option<Self> {
        let page = |field: FieldAsk| {
            let question = format!("Jira needs this field: {}", field.name);
            let entry = List::new(field.options).map_or_else(Entry::text, Entry::List);
            Page::new(Asks::Field(field.id), "Fill in", &question, entry)
        };
        Self::new(id, action, fields.into_iter().map(page).collect())
    }

    fn new(id: u64, action: Action, pages: VecDeque<Page>) -> Option<Self> {
        let open = pages.len();
        (open > 0).then_some(Self {
            id,
            action,
            pages,
            open,
        })
    }

    /// From the first page on. Each still has its answer, ready to be sent.
    pub fn again(self) -> Self {
        let fresh = |page: Page| Page {
            shown: Shown::default(),
            ..page
        };
        Self {
            open: self.pages.len(),
            pages: self.pages.into_iter().map(fresh).collect(),
            ..self
        }
    }

    pub fn on_key(&mut self, event: KeyEvent, now: Timestamp) -> Reaction {
        let is_undo = self.is_undo();
        let page = self.pages.front_mut();
        let Some(page) = page.filter(|page| page.shown.was_drawn()) else {
            return Reaction::Open;
        };
        if event.code == KeyCode::Esc {
            return Reaction::Cancelled { is_undo };
        }
        let takes_answers = page.shown.takes_answers(now);
        if is_undo && page.entry.is_skip(event) {
            return if takes_answers {
                Reaction::Skipped(self.id)
            } else {
                Reaction::Open
            };
        }
        if page.entry.is_answer(event) && !takes_answers {
            return Reaction::Open;
        }
        let Some(value) = page.entry.on_key(event) else {
            return Reaction::Open;
        };
        self.action = with_answer(self.action.clone(), &page.asks, value);
        self.pages.rotate_left(1);
        self.open -= 1;
        if self.open == 0 {
            return Reaction::Answered(self.id, self.action.clone());
        }
        Reaction::Open
    }

    fn is_undo(&self) -> bool {
        matches!(self.action, Action::Undo { .. })
    }

    pub fn on_paste(&mut self, text: &str) {
        let page = self.pages.front_mut();
        let page = page.filter(|page| page.shown.was_drawn());
        if let Some(Entry::Text { input, is_missing }) = page.map(|page| &mut page.entry) {
            input.insert(text);
            *is_missing = false;
        }
    }

    /// Draws a box in the middle of `body`. `waiting` more questions follow.
    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        waiting: usize,
    ) {
        let Some(page) = self.pages.front() else {
            return;
        };
        page.shown.note(now);
        let mut title = page.title.to_string();
        let count = self.pages.len();
        if count > 1 {
            let number = count - self.open + 1;
            title = format!("{title} ({number} of {count})");
        }
        if waiting > 0 {
            title = format!("{title} ({waiting} more)");
        }
        let hints = page.entry.hints(self.is_undo());
        page.draw(frame, body, theme, &title, &hints);
    }
}

impl Page {
    fn new(asks: Asks, title: &'static str, question: &str, entry: Entry) -> Self {
        Self {
            asks,
            title,
            question: clean(question.trim()),
            entry,
            shown: Shown::default(),
        }
    }

    fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, title: &str, hints: &[Hint]) {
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
                let (before, after) = input.visible(INNER - 3);
                cursor = Some(2 + width(before));
                let sign = Span::styled("> ", theme.key());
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
        lines.push(hints.iter().flat_map(|h| draw_hint(h, theme)).collect());
        let inside = draw_box(frame, body, theme, title, &foot, lines);
        if let Some(column) = cursor {
            let [x, y] = [column, above].map(|cells| u16::try_from(cells).unwrap_or(0));
            frame.set_cursor_position(Position::new(inside.x + x, inside.y + y));
        }
    }

    /// A question that is too long ends with a sign for that.
    fn question_rows(&self) -> Vec<Line<'static>> {
        let mut rows = wrap(&self.question, INNER);
        if rows.len() > MOST_ROWS {
            rows.truncate(MOST_ROWS - 1);
            rows.push("…".into());
        }
        rows.into_iter().map(Line::raw).collect()
    }
}

impl Entry {
    fn text() -> Self {
        Self::Text {
            input: Input::default(),
            is_missing: false,
        }
    }

    /// The answer, once there is one.
    fn on_key(&mut self, event: KeyEvent) -> Option<String> {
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
    fn is_answer(&self, event: KeyEvent) -> bool {
        let is_digit = matches!(event.code, KeyCode::Char(c) if c.is_ascii_digit());
        event.code == KeyCode::Enter || (is_digit && matches!(self, Self::List(_)))
    }

    /// In a text, the usual key is a letter, and the other one deletes the text.
    fn is_skip(&self, event: KeyEvent) -> bool {
        match self {
            Self::List(_) => is_plain(event, SKIP),
            Self::Text { input, .. } => {
                let is_ctrl = event.modifiers == KeyModifiers::CONTROL;
                is_ctrl && event.code == KeyCode::Char(SKIP) && input.text().is_empty()
            }
        }
    }

    /// The keys that work now.
    fn hints(&self, is_undo: bool) -> Vec<Hint> {
        let (keys, skip) = match self {
            Self::List(list) => {
                let choose = (list.keys_to_choose(), "Choose");
                let keys = vec![choose, ("j".into(), "Down"), ("k".into(), "Up")];
                (keys, Some("u"))
            }
            Self::Text { input, .. } => {
                let skip = input.text().is_empty().then_some("Ctrl+u");
                (vec![("Enter".into(), "Go on")], skip)
            }
        };
        let skip = skip.filter(|_| is_undo).map(|key| (key.into(), "Skip"));
        let cancel = ("Esc".into(), "Cancel");
        keys.into_iter().chain(skip).chain([cancel]).collect()
    }
}

/// The action with one more answer. A new one replaces an older one for the
/// same field, which Jira did not take.
fn with_answer(action: Action, asks: &Asks, value: String) -> Action {
    let add = |via: Option<String>, fields: Vec<FieldAnswer>| match asks {
        Asks::Way => (Some(value), fields),
        Asks::Field(id) => {
            let others = fields.into_iter().filter(|field| field.id != *id);
            let new = FieldAnswer {
                id: id.clone(),
                value,
            };
            (via, others.chain([new]).collect())
        }
    };
    match action {
        Action::MoveStory {
            key,
            to,
            via,
            fields,
        } => {
            let (via, fields) = add(via, fields);
            Action::MoveStory {
                key,
                to,
                via,
                fields,
            }
        }
        Action::Undo { via, fields } => {
            let (via, fields) = add(via, fields);
            Action::Undo { via, fields }
        }
        // Jira asks nothing about these.
        other @ (Action::Rank { .. } | Action::SetSprint { .. } | Action::SkipUndo) => other,
    }
}
