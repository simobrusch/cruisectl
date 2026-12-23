//! What a program is doing, from what it reports and what it shows.

use std::collections::BTreeMap;
use std::time::Duration;

use jiff::Timestamp;

use crate::domain::{SessionState, Wants, Why};
use crate::terminal::{Blocked, Report, Status as Reported};

/// More parts of a program than this are not kept apart.
const MAX_PARTS: usize = 64;

#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// So long after its last output, a program counts as quiet.
    pub quiet: Duration,
    /// So long without news, an agent has stalled.
    pub stalled: Duration,
    /// So many files and folders of an agent are looked at.
    pub files: usize,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(5),
            stalled: Duration::from_secs(10 * 60),
            files: 200_000,
        }
    }
}

/// The times are handed in, so none of this looks at a clock.
pub struct Status {
    patience: Patience,
    /// The last report of each part of the program.
    parts: BTreeMap<String, Part>,
    last_output: Timestamp,
    /// When something last showed that the program gets on.
    last_news: Timestamp,
    has_stalled: bool,
    /// Whether there were too many files to look at since the last news.
    is_unwatched: bool,
}

#[derive(PartialEq, Eq)]
struct Part {
    status: Reported,
    message: String,
}

impl Status {
    pub fn new(patience: Patience, now: Timestamp) -> Self {
        Self {
            patience,
            parts: BTreeMap::new(),
            last_output: now,
            last_news: now,
            has_stalled: false,
            is_unwatched: false,
        }
    }

    pub fn wrote(&mut self, now: Timestamp) {
        self.last_output = now;
    }

    pub fn reported(&mut self, report: Report, now: Timestamp) {
        let Report {
            id,
            status,
            message,
        } = report;
        let is_news = if status == Reported::Clear {
            let (below, before) = (format!("{id}/"), self.parts.len());
            self.parts
                .retain(|part, _| !id.is_empty() && *part != id && !part.starts_with(&below));
            self.parts.len() != before
        } else if self.parts.len() < MAX_PARTS || self.parts.contains_key(&id) {
            let part = Part { status, message };
            let is_other = self.parts.get(&id) != Some(&part);
            self.parts.insert(id, part);
            is_other
        } else {
            false
        };
        // Who repeats the same may hang.
        if is_news {
            self.has_news(now);
        }
    }

    /// The user has answered, or whatever they typed: what the program waited for
    /// is old now. Only its next report tells whether it still waits.
    pub fn typed(&mut self, now: Timestamp) {
        self.parts
            .retain(|_, part| part.status == Reported::Working);
        self.has_news(now);
    }

    /// The program shows another text or has changed a file.
    pub fn has_news(&mut self, now: Timestamp) {
        self.last_news = now;
        self.has_stalled = false;
        self.is_unwatched = false;
    }

    /// Whether it is time to look for changed files, and since when they count.
    pub fn silent_since(&self, now: Timestamp) -> Option<Timestamp> {
        let is_waiting = matches!(self.reported_state(), Some(SessionState::Waiting(_)));
        let is_silent = has_passed(self.last_news, now, self.patience.stalled);
        (is_silent && !is_waiting).then_some(self.last_news)
    }

    /// How long until [`Status::silent_since`] has an answer, if only time passes.
    pub fn silent_in(&self, now: Timestamp) -> Option<Duration> {
        let is_waiting = matches!(self.reported_state(), Some(SessionState::Waiting(_)));
        (!is_waiting).then(|| left(self.last_news, now, self.patience.stalled))
    }

    /// The same for a program that reports nothing and isn't quiet yet.
    pub fn quiet_in(&self, now: Timestamp) -> Option<Duration> {
        let state = self.state(now);
        let is_loud = state == SessionState::Running { quiet_since: None };
        is_loud.then(|| left(self.last_output, now, self.patience.quiet))
    }

    /// No file was changed either.
    pub fn stalled(&mut self) {
        self.has_stalled = true;
    }

    /// There are too many files to look at.
    pub fn unwatched(&mut self) {
        self.is_unwatched = true;
    }

    /// Since when nobody can tell whether the program gets on.
    pub fn unwatched_since(&self) -> Option<Timestamp> {
        self.is_unwatched.then_some(self.last_news)
    }

    /// The computer slept until now, so nobody could get on.
    pub fn slept(&mut self, now: Timestamp) {
        self.last_news = now;
    }

    pub fn state(&self, now: Timestamp) -> SessionState {
        if self.has_stalled {
            return SessionState::Stalled;
        }
        self.reported_state().unwrap_or_else(|| {
            let is_quiet = has_passed(self.last_output, now, self.patience.quiet);
            SessionState::Running {
                quiet_since: is_quiet.then_some(self.last_output),
            }
        })
    }

    /// A question of any part comes first, then the work of any part.
    fn reported_state(&self) -> Option<SessionState> {
        let mut parts = self.parts.values();
        let question = parts.find_map(|part| match part.status {
            Reported::Blocked(blocked) => Some(waiting(wants(blocked), &part.message)),
            _ => None,
        });
        if question.is_some() {
            return question;
        }
        if self
            .parts
            .values()
            .any(|part| part.status == Reported::Working)
        {
            return Some(SessionState::Working);
        }
        let last = self.parts.values().next()?;
        Some(waiting(Wants::Turn, &last.message))
    }
}

fn waiting(wants: Wants, text: &str) -> SessionState {
    SessionState::Waiting(Why {
        wants,
        text: text.into(),
    })
}

fn wants(blocked: Blocked) -> Wants {
    match blocked {
        Blocked::Unknown => Wants::Unknown,
        Blocked::Permission => Wants::Permission,
        Blocked::Question => Wants::Answer,
        Blocked::Login => Wants::Login,
    }
}

fn left(since: Timestamp, now: Timestamp, time: Duration) -> Duration {
    let passed = Duration::try_from(now.duration_since(since)).unwrap_or_default();
    time.saturating_sub(passed)
}

/// A clock that was set back must not make anything old.
fn has_passed(since: Timestamp, now: Timestamp, time: Duration) -> bool {
    Duration::try_from(now.duration_since(since)).is_ok_and(|passed| passed >= time)
}

#[cfg(test)]
mod tests;
