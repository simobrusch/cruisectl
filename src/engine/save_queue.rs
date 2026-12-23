//! What still has to be saved, and in which order.

use std::collections::{BTreeMap, VecDeque};

use tokio::sync::oneshot::{Receiver, Sender, channel};
use uuid::Uuid;

use super::disk::Report;
use super::trouble::Source;
use crate::domain::{LogEntry, Stage};
use crate::store::{Store, StoreError};

const LOG: &str = "the action log";

pub type Save = Box<dyn Fn(&mut Store) -> Result<(), StoreError> + Send>;

/// Data that replaces all that was saved from the same source before.
pub struct Part {
    pub source: Source,
    /// For the user, such as `the board`.
    pub name: &'static str,
    pub save: Save,
}

pub enum Job {
    Entry(LogEntry),
    Part(Part),
}

struct Waiting {
    entry: LogEntry,
    /// For an action that must not be sent before its entry is saved.
    tell: Option<Sender<Result<(), String>>>,
}

#[derive(Default)]
pub struct SaveQueue {
    /// Oldest first. An entry stays here until it is saved.
    log: VecDeque<Waiting>,
    /// Whether to try to save the log. After a failure, that needs a reason.
    is_log_due: bool,
    parts: BTreeMap<Source, Part>,
    /// The names of what was tried, but is not saved: it failed or still runs.
    unsaved: BTreeMap<Source, &'static str>,
    is_closed: bool,
}

impl SaveQueue {
    pub fn add_entry(&mut self, entry: LogEntry) {
        self.add_quietly(entry);
        self.is_log_due = true;
    }

    /// Leaves it to the next save of the log.
    pub fn add_quietly(&mut self, entry: LogEntry) {
        self.log.push_back(Waiting { entry, tell: None });
    }

    /// The receiver hears whether the entry of an action was saved. If not, it
    /// is dropped, since the action must not be sent then.
    pub fn add_sent(&mut self, entry: LogEntry) -> Receiver<Result<(), String>> {
        let (tell, saved) = channel();
        let tell = Some(tell);
        self.log.push_back(Waiting { entry, tell });
        self.is_log_due = true;
        saved
    }

    pub fn retry_log(&mut self) {
        self.is_log_due = !self.log.is_empty();
    }

    /// Takes the place of older data that still waits. A board brings its age, so
    /// it does that for an age too. An age is no board and waits behind one.
    pub fn add_part(&mut self, part: Part) {
        if part.source == Source::SavedBoard {
            self.parts.remove(&Source::SavedAge);
            self.unsaved.remove(&Source::SavedAge);
        }
        self.parts.insert(part.source, part);
    }

    pub fn has_work(&self) -> bool {
        !self.is_closed && (self.is_log_due || !self.parts.is_empty())
    }

    /// The log goes first, since actions wait for it.
    pub fn next(&mut self) -> Option<Job> {
        if !self.has_work() {
            return None;
        }
        match self.log.front().filter(|_| self.is_log_due) {
            Some(first) => Some(Job::Entry(first.entry.clone())),
            None => self.next_part().map(Job::Part),
        }
    }

    fn next_part(&mut self) -> Option<Part> {
        let (source, part) = self.parts.pop_first()?;
        self.unsaved.insert(source, part.name);
        Some(part)
    }

    /// What became of the first entry.
    pub fn log_done(&mut self, saved: Result<(), StoreError>) -> Report {
        match &saved {
            Ok(()) => self.entry_saved(),
            Err(error) => self.log_failed(&error.to_string()),
        }
        Report {
            source: Source::SavedLog,
            name: LOG,
            saved,
        }
    }

    fn entry_saved(&mut self) {
        self.unsaved.remove(&Source::SavedLog);
        let first = self.log.pop_front();
        self.is_log_due = !self.log.is_empty();
        if let Some(tell) = first.and_then(|first| first.tell) {
            // After a stop, nobody listens any more.
            let _ = tell.send(Ok(()));
        }
    }

    /// The first entry is not saved. All others wait behind it, so that the
    /// order stays right.
    pub fn log_failed(&mut self, why: &str) {
        self.unsaved.insert(Source::SavedLog, LOG);
        self.is_log_due = false;
        let waiting = std::mem::take(&mut self.log);
        let (sent, others): (Vec<_>, Vec<_>) = waiting.into_iter().partition(Waiting::is_sent);
        let dropped: Vec<Option<Uuid>> = sent.iter().map(|waiting| waiting.entry.id).collect();
        for tell in sent.into_iter().filter_map(|waiting| waiting.tell) {
            let _ = tell.send(Err(why.into()));
        }
        // What is left of an action after a stop is its only entry now.
        let alone = |waiting: Waiting| Waiting {
            entry: LogEntry {
                id: waiting.entry.id.filter(|id| !dropped.contains(&Some(*id))),
                ..waiting.entry
            },
            ..waiting
        };
        self.log = others.into_iter().map(alone).collect();
    }

    pub fn part_saved(&mut self, source: Source) {
        self.unsaved.remove(&source);
    }

    /// Whether the last data of this source is not saved: it waits, is on its way
    /// or failed.
    pub fn lacks(&self, source: Source) -> bool {
        self.parts.contains_key(&source) || self.unsaved.contains_key(&source)
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed
    }

    /// Saves nothing any more. Returns the names of what is not saved.
    pub fn close(&mut self) -> Vec<&'static str> {
        self.is_closed = true;
        let mut lost = self.unsaved.clone();
        lost.extend(self.parts.values().map(|part| (part.source, part.name)));
        if !self.log.is_empty() {
            lost.insert(Source::SavedLog, LOG);
        }
        lost.into_values().collect()
    }
}

impl Waiting {
    fn is_sent(&self) -> bool {
        self.entry.stage == Stage::Sent
    }
}
