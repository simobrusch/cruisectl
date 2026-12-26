//! What the message line has to say about the last actions.

use std::cell::Cell;
use std::collections::VecDeque;

use jiff::{SignedDuration, Timestamp};

use crate::domain::StoryKey;
use crate::ui::hits::Target;
use crate::ui::text::clean;

/// So long, the text of a program stays the same.
const PAUSE: SignedDuration = SignedDuration::from_secs(3);
const NO_REASON: &str = "That didn't work, and there is no reason given.";

/// Failures and other news. Each goes with the first key after it was shown,
/// so nothing gets lost while something else covers the line.
#[derive(Default)]
pub(super) struct Messages {
    failures: VecDeque<Message>,
    news: Option<Message>,
    programs: Programs,
    /// Whether the first failure was drawn.
    failure_seen: Cell<bool>,
    news_seen: Cell<bool>,
}

/// What programs say, and what we say about them. It never hides anything else,
/// and doesn't change all the time.
#[derive(Default)]
struct Programs {
    shown: Option<Message>,
    /// Whether the user has to see what is shown.
    must_be_seen: bool,
    seen: Cell<bool>,
    /// The newest one, until it is time for it.
    next: Option<Note>,
    changed_at: Option<Timestamp>,
}

struct Note {
    text: String,
    name: String,
    must_be_seen: bool,
}

struct Message {
    text: String,
    /// What a click on it does.
    offer: Option<Target>,
    /// The name of the program in the text, without its number.
    name: Option<String>,
    /// The story that an agent could start for now.
    agent_for: Option<StoryKey>,
}

/// The message to draw.
pub(super) struct Shown<'a> {
    pub text: &'a str,
    pub failed: bool,
    /// How many failures wait behind it.
    pub more: usize,
    pub offer: Option<&'a Target>,
    /// Whether this is about what the user did, and not about a program. One of
    /// those could cover the others with its messages.
    pub is_ours: bool,
    /// The name of the program in the text, which can be shorter.
    pub name: Option<&'a str>,
    pub agent_for: Option<&'a StoryKey>,
}

impl Programs {
    fn is_unseen(&self) -> bool {
        self.shown.is_some() && self.must_be_seen && !self.seen.get()
    }
}

impl Messages {
    pub fn inform(&mut self, text: &str) {
        self.inform_with(text, None);
    }

    pub fn inform_with(&mut self, text: &str, offer: Option<Target>) {
        let text = clean(text);
        let message = Message {
            text,
            offer,
            agent_for: None,
            name: None,
        };
        self.news = Some(message).filter(|message| !message.text.is_empty());
        self.news_seen.set(false);
    }

    /// Also offers an agent for this story, as long as the news is there.
    pub fn offer_agent(&mut self, story: StoryKey) {
        if let Some(news) = &mut self.news {
            news.agent_for = Some(story);
        }
    }

    /// Something that a program says. `name` is what the text calls it.
    pub fn pass_on(&mut self, text: &str, name: &str) {
        let (text, name) = (clean(text), clean(name));
        let waits = self.programs.next.as_ref();
        if !text.trim().is_empty() && !waits.is_some_and(|note| note.must_be_seen) {
            let must_be_seen = false;
            self.programs.next = Some(Note {
                text,
                name,
                must_be_seen,
            });
        }
    }

    /// Something that a program did to the user. Nothing that programs say can
    /// hide it.
    pub fn report(&mut self, text: &str, name: &str) {
        self.programs.next = Some(Note {
            text: clean(text),
            name: clean(name),
            must_be_seen: true,
        });
    }

    pub fn on_tick(&mut self, now: Timestamp) {
        if self.programs.is_unseen() {
            // Its time begins once nothing covers it.
            self.programs.changed_at = Some(now);
            return;
        }
        let since = self.programs.changed_at.map(|at| now.duration_since(at));
        // The clock may have gone back.
        if since.is_some_and(|since| (SignedDuration::ZERO..PAUSE).contains(&since)) {
            return;
        }
        if let Some(note) = self.programs.next.take() {
            self.programs.shown = Some(Message {
                text: note.text,
                offer: None,
                agent_for: None,
                name: Some(note.name),
            });
            self.programs.must_be_seen = note.must_be_seen;
            self.programs.seen.set(false);
            self.programs.changed_at = Some(now);
        }
    }

    pub fn has_news(&self) -> bool {
        self.news.is_some()
    }

    /// Takes the place of this news, but not of any other.
    pub fn go_on(&mut self, from: &str, text: &str) {
        if self.news.as_ref().is_none_or(|news| news.text == from) {
            self.inform(text);
        }
    }

    /// Drops this news, if it's still there.
    pub fn take_back(&mut self, text: &str) {
        self.news.take_if(|news| news.text == text);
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
            self.failures.push_back(Message {
                text,
                offer,
                name: None,
                agent_for: None,
            });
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
        if self.programs.seen.take() {
            self.programs.shown = None;
        }
    }

    /// Failures first, and programs last. Call this only to draw it, because it counts as seen.
    pub fn show(&self) -> Option<Shown<'_>> {
        if let Some(Message { text, offer, .. }) = self.failures.front() {
            self.failure_seen.set(true);
            return Some(Shown {
                text,
                failed: true,
                more: self.failures.len() - 1,
                offer: offer.as_ref(),
                agent_for: None,
                is_ours: true,
                name: None,
            });
        }
        let (message, seen) = match (&self.news, &self.programs.shown) {
            (Some(news), _) => (news, &self.news_seen),
            (None, program) => (program.as_ref()?, &self.programs.seen),
        };
        seen.set(true);
        Some(Shown {
            text: &message.text,
            failed: false,
            more: 0,
            offer: message.offer.as_ref(),
            agent_for: message.agent_for.as_ref(),
            is_ours: self.news.is_some(),
            name: message.name.as_deref(),
        })
    }
}
