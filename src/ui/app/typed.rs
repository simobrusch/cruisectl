//! A question that needs a certain word instead of a yes, such as the name of the
//! place where something will be deployed.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;

use super::choices::page::{Asks, Entry, Page};
use super::deeds::Asked;
use super::hints::Hint;
use crate::ui::hits::{Hits, Target};
use crate::ui::theme::Theme;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// The question is still open.
    Open,
    /// Only the engine knows whether it is the right one.
    Typed(String),
    Cancelled,
}

#[derive(Debug)]
pub(super) struct TypedWord {
    page: Page,
    asked: Asked,
}

impl TypedWord {
    pub fn new(question: &str, asked: Asked) -> Self {
        let page = Page::new(Asks::Way, "Please confirm", question, Entry::text());
        Self {
            page: page.whole(),
            asked,
        }
    }

    pub fn asked(&self) -> &Asked {
        &self.asked
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.page.shown.takes_answers(now)
    }

    /// Nothing counts before the question was on the screen for a moment.
    pub fn on_key(&mut self, event: KeyEvent, now: Timestamp) -> Word {
        if event.code == KeyCode::Esc && self.page.shown.was_drawn() {
            return Word::Cancelled;
        }
        if !self.takes_answers(now) || self.page.on_scroll_key(event) {
            return Word::Open;
        }
        self.page
            .entry
            .on_key(event)
            .map_or(Word::Open, Word::Typed)
    }

    pub fn on_paste(&mut self, text: &str) {
        if let Entry::Text { input, .. } = &mut self.page.entry {
            input.insert(text);
        }
    }

    pub fn point(&mut self, text: &str, limit: usize, column: usize) {
        if let Entry::Text { input, .. } = &mut self.page.entry {
            input.point(text, limit, column);
        }
    }

    pub fn draw(&self, frame: &mut Frame, body: Rect, theme: Theme, now: Timestamp, hits: &Hits) {
        self.page.shown.note(now);
        let mut hints = vec![
            Hint::new("Enter", "Go on", Target::key(KeyCode::Enter)),
            Hint::new("Esc", "Cancel", Target::key(KeyCode::Esc)),
        ];
        if self.page.scrolls(body) {
            hints.extend([
                Hint::new("\u{2193}", "Read on", Target::key(KeyCode::Down)),
                Hint::new("\u{2191}", "Back up", Target::key(KeyCode::Up)),
            ]);
        }
        let inside = self.page.draw(frame, body, theme, self.page.title, &hints);
        self.page.place(hits, body, inside, &hints);
    }
}
