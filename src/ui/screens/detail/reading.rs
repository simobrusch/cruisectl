//! The whole story behind an item: when to ask for it, and what counts.

use jiff::{SignedDuration, Timestamp};
use ratatui::style::Style;

use super::words::{LOADING_STORY, age};
use crate::domain::{StoryDetails, StoryKey, Unread};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// How often to ask while the story is open.
const REFRESH: SignedDuration = SignedDuration::from_secs(20);
/// How long the newest comments are enough. A change further up shows only
/// after that.
const NEWEST_ONLY: SignedDuration = SignedDuration::from_mins(5);
/// The same after a reading that lacks comments.
const NEWEST_ONLY_AFTER_TROUBLE: SignedDuration = SignedDuration::from_mins(1);

/// A question to the engine, and when it was asked.
#[derive(Debug, Clone, Copy)]
struct Asked {
    number: u64,
    at: Timestamp,
    is_open: bool,
    /// The number of comments that were here, or `None` to get all of them.
    known_comments: Option<u64>,
}

/// The last reading that was meant to bring all comments.
#[derive(Debug, Clone, Copy)]
struct Whole {
    at: Timestamp,
    is_complete: bool,
}

/// What is known of one story. The last text stays until a newer one comes.
#[derive(Debug)]
pub struct Reading {
    key: StoryKey,
    details: Option<Box<StoryDetails>>,
    /// When the text was asked for.
    from: Timestamp,
    /// Why the last question brought no text.
    problem: Option<String>,
    /// Whether only the user can want the next question.
    is_final: bool,
    asked: Option<Asked>,
    whole: Option<Whole>,
}

impl Reading {
    pub fn of(key: StoryKey) -> Self {
        Self {
            key,
            details: None,
            from: Timestamp::UNIX_EPOCH,
            problem: None,
            is_final: false,
            asked: None,
            whole: None,
        }
    }

    pub fn key(&self) -> &StoryKey {
        &self.key
    }

    pub fn details(&self) -> Option<&StoryDetails> {
        self.details.as_deref()
    }

    /// Why the last question brought no text.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Whether it is time for a question. A clock that was set back must not
    /// put it off.
    pub fn is_due(&self, now: Timestamp) -> bool {
        let is_time = |asked: Asked| {
            let waited = now.duration_since(asked.at);
            !asked.is_open && !(SignedDuration::ZERO..REFRESH).contains(&waited)
        };
        !self.is_final && self.asked.is_none_or(is_time)
    }

    /// Returns the number of comments that are here, if the newest ones are
    /// enough this time.
    pub fn ask(&mut self, number: u64, now: Timestamp) -> Option<u64> {
        let known_comments = self.known_comments(now);
        self.asked = Some(Asked {
            number,
            at: now,
            is_open: true,
            known_comments,
        });
        known_comments
    }

    fn known_comments(&self, now: Timestamp) -> Option<u64> {
        let (details, whole) = (self.details.as_ref()?, self.whole?);
        let limit = if whole.is_complete {
            NEWEST_ONLY
        } else {
            NEWEST_ONLY_AFTER_TROUBLE
        };
        let age = now.duration_since(whole.at);
        let is_young = (SignedDuration::ZERO..limit).contains(&age);
        is_young.then_some(details.comment_total)
    }

    /// Makes a question for everything due, unless one is on its way.
    pub fn want_all(&mut self) {
        let is_coming = |asked: Asked| asked.is_open && asked.known_comments.is_none();
        if !self.asked.is_some_and(is_coming) {
            self.is_final = false;
            self.asked = None;
            self.whole = None;
        }
    }

    /// Whether the question with this number is still open.
    pub fn waits_for(&self, number: u64) -> bool {
        let asked = self.asked.as_ref();
        asked.is_some_and(|asked| asked.is_open && asked.number == number)
    }

    /// Nobody will answer any more.
    pub fn forget_question(&mut self) {
        self.asked = None;
    }

    /// Takes the answer to the last question and says whether the text changed.
    /// Any other answer is too old.
    pub fn answer(
        &mut self,
        number: u64,
        key: &StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    ) -> bool {
        let asked = self
            .asked
            .filter(|asked| asked.is_open && asked.number == number && self.key == *key);
        let Some(asked) = asked else {
            return false;
        };
        self.asked = Some(Asked {
            is_open: false,
            ..asked
        });
        match answer {
            Ok(details) => {
                self.problem = None;
                self.from = asked.at;
                let details = self.completed(asked, details);
                let is_new = self.details.as_ref() != Some(&details);
                self.details = Some(details);
                is_new
            }
            Err(unread) => {
                self.is_final = unread.is_final;
                self.problem = Some(clean(&unread.why));
                false
            }
        }
    }

    /// The answer with the older comments from before, if it lacks them.
    fn completed(&mut self, asked: Asked, new: Box<StoryDetails>) -> Box<StoryDetails> {
        let is_complete = new.comments_problem.is_none();
        let has_all = is_complete && asked.known_comments != Some(new.comment_total);
        if has_all || asked.known_comments.is_none() {
            self.whole = Some(Whole {
                at: asked.at,
                is_complete,
            });
        }
        match &self.details {
            Some(old) if !has_all => Box::new(new.with_older_of(old)),
            _ => new,
        }
    }

    /// What to say above the text about its state.
    pub fn state(&self, now: Timestamp, theme: Theme) -> Option<(String, Style)> {
        if let Some(problem) = &self.problem {
            let text = match (&self.details, age(now, self.from).as_str()) {
                (None, _) => "Only the short text is here.".into(),
                (_, "now") => "This text is from just now.".into(),
                (_, age) => format!("This text is from {age} ago."),
            };
            return Some((format!("! {text} {problem}"), theme.warning()));
        }
        let is_first = self.details.is_none() && self.is_waiting();
        is_first.then(|| (LOADING_STORY.into(), theme.dim()))
    }

    /// Whether something could not be read, so that a new try may help.
    pub fn lacks_text(&self) -> bool {
        let details = self.details.as_ref();
        let lacks_comments = details.is_some_and(|details| details.comments_problem.is_some());
        self.problem.is_some() || lacks_comments
    }

    /// Whether a newer text is on its way.
    pub fn is_updating(&self) -> bool {
        self.is_waiting() && (self.details.is_some() || self.problem.is_some())
    }

    pub fn is_waiting(&self) -> bool {
        self.asked.is_some_and(|asked| asked.is_open)
    }
}
