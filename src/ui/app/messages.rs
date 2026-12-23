//! What the message line has to say about the last actions.

use std::cell::Cell;
use std::collections::VecDeque;

use crate::ui::text::clean;

const NO_REASON: &str = "That didn't work, and there is no reason given.";

/// Failures and other news. Each goes with the first key after it was shown,
/// so nothing gets lost while something else covers the line.
#[derive(Default)]
pub(super) struct Messages {
    failures: VecDeque<String>,
    news: Option<String>,
    /// Whether the first failure was drawn.
    failure_seen: Cell<bool>,
    news_seen: Cell<bool>,
}

/// The message to draw.
pub(super) struct Shown<'a> {
    pub text: &'a str,
    pub failed: bool,
    /// How many failures wait behind it.
    pub more: usize,
}

impl Messages {
    pub fn inform(&mut self, text: &str) {
        self.news = Some(clean(text)).filter(|text| !text.is_empty());
        self.news_seen.set(false);
    }

    /// Drops what turned out to be wrong. Failures stay.
    pub fn forget_news(&mut self) {
        self.news = None;
    }

    /// The same text waits only once, however often a key is pressed.
    pub fn fail(&mut self, text: &str) {
        let text = clean(text);
        let empty = text.trim().is_empty();
        let text = if empty { NO_REASON.into() } else { text };
        if !self.failures.contains(&text) {
            self.failures.push_back(text);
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
        if let Some(text) = self.failures.front() {
            self.failure_seen.set(true);
            return Some(Shown {
                text,
                failed: true,
                more: self.failures.len() - 1,
            });
        }
        let text = self.news.as_deref()?;
        self.news_seen.set(true);
        Some(Shown {
            text,
            failed: false,
            more: 0,
        })
    }
}
