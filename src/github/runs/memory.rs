//! Whose jobs were read, so that nothing is asked for again without a reason.

use std::collections::HashMap;

use super::raw::RawRun;
use super::{MOST_READ, RunRound};
use crate::domain::{Run, RunState};

/// A run that no answer had for so many rounds is forgotten.
const KEPT: u64 = 100;

/// What is known about one repo.
#[derive(Debug, Default)]
pub struct Memory {
    round: u64,
    /// By ID and attempt.
    seen: HashMap<(u64, u32), Seen>,
    /// The name and the file of each workflow, by its ID.
    workflows: HashMap<u64, (String, String)>,
}

#[derive(Debug, Default)]
struct Seen {
    /// In which round an answer had it last.
    round: u64,
    /// Whether it was ever seen before its end.
    went_on: bool,
    /// In which round its jobs were asked for last.
    asked: Option<u64>,
    /// In which state it was when its jobs were read last.
    read: Option<RunState>,
}

impl Memory {
    /// Without an earlier answer, the caller needs the jobs anew.
    pub fn begin(&mut self, is_whole: bool) {
        self.round += 1;
        let oldest = self.round.saturating_sub(KEPT);
        self.seen.retain(|_, seen| seen.round >= oldest);
        if is_whole {
            self.seen.values_mut().for_each(|seen| seen.read = None);
        }
    }

    pub fn note_workflows<'a>(&mut self, runs: impl IntoIterator<Item = &'a RawRun>) {
        for run in runs {
            let names = (run.workflow(), run.file().into());
            self.workflows.insert(run.workflow_id, names);
        }
    }

    /// The name of its workflow, with the file if another one has the same name.
    /// Otherwise a run of one would seem to replace a failed one of the other.
    pub fn workflow(&self, run: &RawRun) -> String {
        let name = run.workflow();
        let mut others = self.workflows.iter();
        let is_shared = others.any(|(id, (other, _))| *id != run.workflow_id && *other == name);
        if is_shared && name != run.file() {
            format!("{name} ({})", run.file())
        } else {
            name
        }
    }

    /// The runs whose jobs to read now. The one on the screen comes first, and then
    /// those that waited longest.
    pub fn due(&mut self, runs: &[Run], round: &RunRound) -> Vec<(u64, u32)> {
        let mut due = Vec::new();
        for run in runs {
            let key = (run.id, run.attempt);
            let seen = self.seen.entry(key).or_default();
            seen.round = self.round;
            seen.went_on |= run.state.may_go_on();
            let is_on_screen = round.on_screen == Some(run.id);
            if is_on_screen || seen.is_due(run.state, round.jobs) {
                due.push((!is_on_screen, seen.asked, key));
            }
        }
        due.sort_unstable();
        due.truncate(MOST_READ);
        for (_, _, key) in &due {
            self.seen.entry(*key).or_default().asked = Some(self.round);
        }
        due.into_iter().map(|(_, _, key)| key).collect()
    }

    /// Nothing more is to be learned about its jobs in this state.
    pub fn has_read(&mut self, run: &Run) {
        self.seen.entry((run.id, run.attempt)).or_default().read = Some(run.state);
    }
}

impl Seen {
    fn is_due(&self, state: RunState, is_time: bool) -> bool {
        match state {
            RunState::Queued | RunState::Running => is_time,
            // Nothing happens there until somebody answers.
            RunState::WaitingForApproval => is_time && self.read != Some(state),
            // Its workflow has not begun, or nobody knows what this is.
            RunState::ActionRequired | RunState::Other => false,
            // How it ended is worth a last look.
            _ => self.went_on && self.read != Some(state),
        }
    }
}
