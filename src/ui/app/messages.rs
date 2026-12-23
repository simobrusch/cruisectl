//! What the message line has to say about the last actions.

use std::cell::Cell;
use std::collections::VecDeque;

use crate::ui::hits::Target;
use crate::ui::text::clean;

const NO_REASON: &str = "That didn't work, and there is no reason given.";

/// Failures and other news. Each goes with the first key after it was shown,
/// so nothing gets lost while something else covers the line.
#[derive(Default)]
pub(super) struct Messages {
    failures: VecDeque<Message>,
    news: Option<Message>,
    /// Whether the first failure was drawn.
    failure_seen: Cell<bool>,
    news_seen: Cell<bool>,
}

struct Message {
    text: String,
    /// What a click on it does.
    offer: Option<Target>,
}

/// The message to draw.
pub(super) struct Shown<'a> {
    pub text: &'a str,
    pub failed: bool,
    /// How many failures wait behind it.
    pub more: usize,
    pub offer: Option<&'a Target>,
}

impl Messages {
    pub fn inform(&mut self, text: &str) {
        self.inform_with(text, None);
    }

    pub fn inform_with(&mut self, text: &str, offer: Option<Target>) {
        let text = clean(text);
        let message = Message { text, offer };
        self.news = Some(message).filter(|message| !message.text.is_empty());
        self.news_seen.set(false);
    }

    /// Drops what turned out to be wrong. Failures stay.
    pub fn forget_news(&mut self) {
        self.news = None;
    }

    /// The same text waits only once, however often a key is pressed.
    pub fn fail(&mut self, text: &str) {
        self.fail_with(text, None);
    }

    pub fn fail_with(&mut self, text: &str, offer: Option<Target>) {
        let text = clean(text);
        let empty = text.trim().is_empty();
        let text = if empty { NO_REASON.into() } else { text };
        if self.failures.iter().all(|failure| failure.text != text) {
            self.failures.push_back(Message { text, offer });
        }
    }

    /// Forgets what was drawn: after a key press, or to make room for something
    /// more important.
    pub fn drop_seen(&mut self) {
        if self.failure_seen.take() {
            self.failures.pop_front();
        }
        if self.news_seen.take() {
            self.news = None;
        }
    }

    /// Failures first. Call this only to draw it, because it counts as seen.
    pub fn show(&self) -> Option<Shown<'_>> {
        if let Some(Message { text, offer }) = self.failures.front() {
            self.failure_seen.set(true);
            return Some(Shown {
                text,
                failed: true,
                more: self.failures.len() - 1,
                offer: offer.as_ref(),
            });
        }
        let Message { text, offer } = self.news.as_ref()?;
        self.news_seen.set(true);
        Some(Shown {
            text,
            failed: false,
            more: 0,
            offer: offer.as_ref(),
        })
    }
}
