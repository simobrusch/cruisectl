//! A box that asks for what Jira needs to make a change: one of several ways,
//! or the values of some fields, one after another.

pub(in crate::ui) mod list;
pub(in crate::ui) mod page;

use std::collections::VecDeque;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::questions::INNER;
use crate::domain::{Action, Choice, FieldAnswer, FieldAsk};
use crate::ui::hits::Hits;
use crate::ui::theme::Theme;
use list::List;
use page::{Asks, Entry, Page};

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
        Self {
            open: self.pages.len(),
            pages: self.pages.into_iter().map(Page::again).collect(),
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

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        let page = self.pages.front();
        page.is_some_and(|page| page.shown.takes_answers(now))
    }

    fn is_undo(&self) -> bool {
        matches!(self.action, Action::Undo { .. })
    }

    pub fn on_paste(&mut self, text: &str) {
        let entry = self.seen_page().map(|page| &mut page.entry);
        if let Some(Entry::Text { input, problem, .. }) = entry {
            input.insert(text);
            *problem = None;
        }
    }

    /// The open page, once somebody has seen it.
    fn seen_page(&mut self) -> Option<&mut Page> {
        let page = self.pages.front_mut();
        page.filter(|page| page.shown.was_drawn())
    }

    /// Puts the cursor on the option with this ID, as the keys for moving do.
    /// `false` if the open page has none.
    pub fn select(&mut self, id: &str) -> bool {
        match self.seen_page().map(|page| &mut page.entry) {
            Some(Entry::List(list)) => list.select(id),
            _ => false,
        }
    }

    /// Puts the cursor into the text at a visible column.
    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        if let Some(Entry::Text { input, .. }) = self.seen_page().map(|page| &mut page.entry) {
            input.point(text, limit, column);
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
        hits: &Hits,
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
        let inside = page.draw(frame, body, theme, &title, &hints);
        page.place(hits, body, inside, &hints);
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
        Action::Undo {
            change,
            via,
            fields,
        } => {
            let (via, fields) = add(via, fields);
            Action::Undo {
                change,
                via,
                fields,
            }
        }
        // Jira asks nothing about these.
        other @ (Action::Rank { .. } | Action::SetSprint { .. } | Action::SkipUndo) => other,
    }
}
