//! What still has to be saved, and in which order.

use std::collections::{BTreeMap, HashSet, VecDeque};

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
    /// Whether the first entry is on its way to the disk.
    is_saving_entry: bool,
    /// Actions that were not sent, since their entry was not saved. Their
    /// results are still to come.
    not_sent: HashSet<Uuid>,
    parts: BTreeMap<Source, Part>,
    /// The names of what was tried, but is not saved: it failed or still runs.
    unsaved: BTreeMap<Source, &'static str>,
    is_closed: bool,
}

impl SaveQueue {
    /// Without the entry that it was sent, the result of an action stands alone.
    /// It waits for the next save then, since the disk has just failed.
    pub fn add_entry(&mut self, entry: LogEntry) {
        let stands_alone = entry.id.is_some_and(|id| self.not_sent.remove(&id));
        let entry = LogEntry {
            id: entry.id.filter(|_| !stands_alone),
            ..entry
        };
        self.log.push_back(Waiting { entry, tell: None });
        self.is_log_due |= !stands_alone;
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

    /// Nobody waits for the entry of this action any more, so it is not sent. If
    /// the entry is on its way to the disk, only its result can correct it.
    pub fn give_up_sent(&mut self, id: Uuid) {
        let first = usize::from(self.is_saving_entry);
        let is_it = |waiting: &Waiting| waiting.is_sent() && waiting.entry.id == Some(id);
        let at = self.log.iter().skip(first).position(is_it);
        if let Some(at) = at {
            self.log.remove(first + at);
            self.not_sent(id);
        }
    }

    /// The entry is gone, so the result has to stand alone.
    fn not_sent(&mut self, id: Uuid) {
        let is_it = |waiting: &&mut Waiting| waiting.entry.id == Some(id);
        match self.log.iter_mut().find(is_it) {
            Some(result) => result.entry.id = None,
            None => {
                self.not_sent.insert(id);
            }
        }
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
        !self.is_closed && (self.has_due_entry() || !self.parts.is_empty())
    }

    fn has_due_entry(&self) -> bool {
        self.is_log_due && !self.log.is_empty()
    }

    /// Whether to stop trying to save a part, since something else is urgent.
    pub fn is_urgent(&self) -> bool {
        self.is_closed || self.has_due_entry()
    }

    /// The log goes first, since actions wait for it.
    pub fn next(&mut self) -> Option<Job> {
        if !self.has_work() {
            return None;
        }
        match self.log.front().filter(|_| self.is_log_due) {
            Some(first) => {
                self.is_saving_entry = true;
                Some(Job::Entry(first.entry.clone()))
            }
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
        self.is_saving_entry = false;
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
        self.is_saving_entry = false;
        self.is_log_due = false;
        let waiting = std::mem::take(&mut self.log);
        let (sent, others): (Vec<_>, Vec<_>) = waiting.into_iter().partition(Waiting::is_sent);
        self.log = others.into();
        for waiting in sent {
            if let Some(id) = waiting.entry.id {
                self.not_sent(id);
            }
            if let Some(tell) = waiting.tell {
                let _ = tell.send(Err(why.into()));
            }
        }
    }

    /// What became of a part. A locked one that made room for the log waits
    /// again, unless there is newer data. Only then there is no report.
    pub fn part_done(&mut self, part: Part, saved: Result<(), StoreError>) -> Option<Report> {
        let is_locked = matches!(&saved, Err(error) if error.is_locked());
        if is_locked && self.has_due_entry() {
            self.give_back(part);
            return None;
        }
        if saved.is_ok() {
            self.unsaved.remove(&part.source);
            if part.source == Source::SavedBoard {
                // It has also cleaned up what was there before.
                self.unsaved.remove(&Source::OldBoard);
            }
        }
        Some(Report {
            source: part.source,
            name: part.name,
            saved,
        })
    }

    /// Newer data stays. A board that waits is newer than this age, since it would
    /// have been saved first otherwise.
    fn give_back(&mut self, part: Part) {
        let has_newer_age =
            part.source == Source::SavedAge && self.parts.contains_key(&Source::SavedBoard);
        if !has_newer_age {
            self.parts.entry(part.source).or_insert(part);
        }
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
