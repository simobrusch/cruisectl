//! What the user can read about every action.
//!
//! The entry of an action is saved before Jira gets the action. If the engine
//! ends before the result is saved too, the next start still knows that Jira
//! may have made it.

use std::collections::HashMap;
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::oneshot::Receiver;
use tokio::time::timeout;
use uuid::Uuid;

use super::core::Engine;
use super::deeds::is_on_github;
use super::disk::Disk;
use super::failure::Failure;
use super::state::State;
use super::text::{self, Label};
use super::trouble::Source;
use crate::domain::{Actor, LogEntry, Stage};

/// How many actions a snapshot shows.
const MAX_LINES: usize = 100;
/// How long an action waits for its entry. A locked database fails earlier, but
/// a disk can also hang.
pub(super) const NOTE_LIMIT: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct ActionLog {
    /// One for each action, newest first.
    lines: Vec<LogEntry>,
    /// The actions that are not finished, by the number of their change.
    running: HashMap<u64, Running>,
}

struct Running {
    entry: LogEntry,
    id: Uuid,
    /// Whether the entry that it is sent was given to the disk.
    is_noted: bool,
}

impl Running {
    fn sent(&self) -> LogEntry {
        LogEntry {
            id: Some(self.id),
            stage: Stage::Sent,
            ..self.entry.clone()
        }
    }
}

impl ActionLog {
    pub fn lines(&self) -> &[LogEntry] {
        &self.lines
    }

    /// Cuts off the oldest lines that are finished.
    fn add(&mut self, entry: LogEntry) {
        self.lines.insert(0, entry);
        let is_finished = |line: &LogEntry| line.stage == Stage::Finished;
        while self.lines.len() > MAX_LINES
            && let Some(last) = self.lines.iter().rposition(is_finished)
        {
            self.lines.remove(last);
        }
    }

    /// Puts the result on the line of its action, which is never cut off.
    fn finish(&mut self, id: Uuid, entry: LogEntry) {
        let is_same = |line: &&mut LogEntry| line.id == Some(id);
        if let Some(line) = self.lines.iter_mut().find(is_same) {
            *line = entry;
        }
    }
}

/// Without a result or an ID.
fn entry(label: &Label, site: Option<String>) -> LogEntry {
    LogEntry {
        at: Timestamp::now(),
        actor: Actor::Me,
        what: label.what.clone(),
        target: label.target.clone(),
        result: String::new(),
        id: None,
        stage: Stage::Finished,
        site,
    }
}

/// Keeps the time, so that the line stays where it is.
fn finished(entry: LogEntry, result: &str) -> LogEntry {
    LogEntry {
        result: result.into(),
        stage: Stage::Finished,
        ..entry
    }
}

/// The result of an entry that has none, because the engine ended too early.
fn unknown(entry: &LogEntry) -> &'static str {
    if is_on_github(&entry.what) {
        LogEntry::UNKNOWN_ON_GITHUB
    } else {
        LogEntry::UNKNOWN
    }
}

impl State {
    fn site(&self) -> Option<String> {
        self.whose
            .account
            .as_ref()
            .map(|account| account.site.clone())
    }

    /// Shows an action that ended before it could be sent.
    pub fn log_action(&mut self, label: &Label, result: &str) {
        let entry = finished(entry(label, self.site()), result);
        self.log.add(entry.clone());
        self.store.add_entry(entry);
    }

    /// For what isn't sent to anyone, such as the start of an agent.
    pub fn log_event(&mut self, actor: Actor, label: &Label, site: Option<String>, result: &str) {
        let entry = LogEntry {
            actor,
            ..finished(entry(label, site), result)
        };
        self.log.add(entry.clone());
        self.store.add_entry(entry);
    }

    /// Shows the change as in progress. [`Engine::note`] saves that.
    pub fn log_start(&mut self, change: u64, label: &Label) {
        let _ = self.log_start_at(change, label, self.site());
    }

    /// The same for something that doesn't go to our own site in Jira. Returns the
    /// time of its line.
    pub fn log_start_at(&mut self, change: u64, label: &Label, site: Option<String>) -> Timestamp {
        let running = Running {
            entry: entry(label, site),
            id: Uuid::new_v4(),
            is_noted: false,
        };
        let at = running.entry.at;
        self.log.add(running.sent());
        self.log.running.insert(change, running);
        at
    }

    pub fn log_end(&mut self, change: u64, label: &Label, result: &str) {
        if !self.log_end_of_begun(change, result) {
            self.log_action(label, result);
        }
    }

    /// Returns whether the change had begun. Otherwise there is nothing to end.
    pub fn log_end_of_begun(&mut self, change: u64, result: &str) -> bool {
        let Some(running) = self.log.running.remove(&change) else {
            return false;
        };
        let Running {
            entry,
            id,
            is_noted,
        } = running;
        let entry = LogEntry {
            // Otherwise it is the only entry.
            id: is_noted.then_some(id),
            ..finished(entry, result)
        };
        self.log.finish(id, entry.clone());
        self.store.add_entry(entry);
        true
    }

    /// Saves what could not be saved before.
    pub fn save_log(&mut self) {
        self.store.retry_log();
    }

    /// Also closes what was sent before the engine ended, for good.
    pub fn load_log(&mut self) {
        let close = |entry: LogEntry| match entry.stage {
            Stage::Sent => {
                let unknown = unknown(&entry);
                finished(entry, unknown)
            }
            Stage::Finished => entry,
        };
        let open = self.store.open_log().unwrap_or_else(|error| {
            self.trouble.add(Source::SavedLog, [error.to_string()]);
            Vec::new()
        });
        for entry in open {
            self.store.add_entry(close(entry));
        }
        // Nothing runs yet that this could hold up.
        for report in self.store.save_waiting() {
            self.note_saved(report.source, report.name, report.saved);
        }
        let recent = self.store.recent_log(MAX_LINES);
        let lines = self.loaded(Source::SavedLog, recent);
        self.log.lines = lines.into_iter().map(close).collect();
    }

    /// Under which ID the log has a change that is not finished.
    #[cfg(test)]
    pub fn log_id(&self, change: u64) -> Option<Uuid> {
        self.log.running.get(&change).map(|running| running.id)
    }

    /// Its later steps need no entry of their own.
    fn next_note(&mut self, change: u64) -> Note {
        let Some(running) = self.log.running.get_mut(&change) else {
            return Note::Missing;
        };
        if running.is_noted {
            return Note::Saved;
        }
        running.is_noted = true;
        Note::Waits(running.id, self.store.add_sent(running.sent()))
    }
}

/// What is known of the entry that a change needs before it is sent.
enum Note {
    /// The change has ended.
    Missing,
    Saved,
    Waits(Uuid, Receiver<Result<(), String>>),
}

impl Engine {
    /// Returns once it is on disk that the change is sent. Otherwise it must
    /// not be sent.
    pub(super) async fn note(&self, change: u64) -> Result<(), Failure> {
        let (disk, id, saved) = {
            let mut state = self.lock();
            let (id, saved) = match state.next_note(change) {
                Note::Missing => return Err(Failure::NotSent),
                Note::Saved => return Ok(()),
                Note::Waits(id, saved) => (id, saved),
            };
            self.save(&state.store);
            (state.store.clone(), id, saved)
        };
        until_noted(&disk, id, saved)
            .await
            .map_err(Failure::NotLogged)
    }
}

async fn until_noted(
    disk: &Disk,
    id: Uuid,
    mut saved: Receiver<Result<(), String>>,
) -> Result<(), String> {
    match timeout(NOTE_LIMIT, &mut saved).await {
        Ok(Ok(saved)) => saved,
        // Without an answer, the save panicked.
        Ok(Err(_)) => Err(text::REPORT.into()),
        Err(_) => {
            disk.give_up_sent(id);
            // The answer may have come just before that.
            saved
                .try_recv()
                .unwrap_or_else(|_| Err(text::SLOW_DISK.into()))
        }
    }
}

#[cfg(test)]
mod tests;
