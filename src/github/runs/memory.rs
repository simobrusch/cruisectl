//! Whose jobs were read, so that nothing is asked for again without a reason.

use std::collections::{BTreeMap, HashMap};

use super::raw::{RawRun, RawWorkflow};
use super::{JobsDue, MOST_READ, RunRound};
use crate::domain::{Run, RunState};

/// A run that no answer had for so many rounds is forgotten.
const KEPT: u64 = 100;
/// GitHub can refuse the jobs of a run for as long as it is in the list. So many rounds
/// pass before they are asked for again.
const REFUSED: u64 = 10;

/// What is known about one repo.
#[derive(Debug, Default)]
pub struct Memory {
    round: u64,
    /// By ID and attempt.
    seen: HashMap<(u64, u32), Seen>,
    /// In which round each run was last asked for by name.
    named: HashMap<u64, u64>,
    /// The name and the file of each workflow, by its ID. Those that are gone stay,
    /// since their runs do.
    workflows: BTreeMap<u64, (String, String)>,
}

#[derive(Debug, Default)]
struct Seen {
    /// In which round an answer had it last.
    round: u64,
    /// Whether it was ever seen before its end.
    went_on: bool,
    /// In which round its jobs were asked for last.
    asked: Option<u64>,
    /// In which state it was then.
    asked_in: Option<RunState>,
    /// In which state it was when its jobs were read last.
    read: Option<RunState>,
}

impl Memory {
    /// Without an earlier answer, the caller needs the jobs anew.
    pub fn begin(&mut self, is_whole: bool) {
        self.round += 1;
        let oldest = self.round.saturating_sub(KEPT);
        self.seen.retain(|_, seen| seen.round >= oldest);
        self.named.retain(|_, round| *round >= oldest);
        if is_whole {
            for seen in self.seen.values_mut() {
                (seen.asked_in, seen.read) = (None, None);
            }
        }
    }

    /// Puts those first that waited longest, so that one without an answer never
    /// keeps out the others.
    pub fn sort_named(&self, ids: &mut [u64]) {
        ids.sort_by_key(|id| self.named.get(id).copied());
    }

    pub fn ask_named(&mut self, id: u64) {
        self.named.insert(id, self.round);
    }

    /// Whether the list of workflows has to tell what this run belongs to.
    pub fn lacks_workflow(&self, run: &RawRun) -> bool {
        run.special_workflow().is_none() && !self.workflows.contains_key(&run.workflow_id)
    }

    /// Takes the list, and names those by their file that it doesn't have.
    pub fn note_workflows(&mut self, list: &[RawWorkflow], runs: &[&RawRun]) {
        let list = list.iter();
        let names = list.map(|x| (x.id, (x.name().to_string(), x.file().to_string())));
        self.workflows.extend(names);
        for run in runs {
            let file = || (run.file().to_string(), run.file().to_string());
            self.workflows.entry(run.workflow_id).or_insert_with(file);
        }
    }

    /// The name to show for its workflow, the same for all of its runs. If an older
    /// workflow has the same one, the file tells them apart. The older one keeps its
    /// name, so that it still looks the same.
    pub fn workflow(&self, run: &RawRun) -> String {
        if let Some(name) = run.special_workflow() {
            return name;
        }
        let Some((name, file)) = self.workflows.get(&run.workflow_id) else {
            return run.file().into();
        };
        let mut older = self.workflows.range(..run.workflow_id);
        if older.any(|(_, (other, _))| other == name) {
            format!("{name} ({file})")
        } else {
            name.clone()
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
            if is_on_screen || seen.is_due(run, self.round, round.due.jobs) {
                due.push((!is_on_screen, seen.asked, key));
            }
        }
        due.sort_unstable();
        due.truncate(MOST_READ);
        due.into_iter().map(|(_, _, key)| key).collect()
    }

    /// Only when a request goes out: whoever the round never got to is next.
    pub fn ask_jobs(&mut self, run: &Run) {
        let seen = self.seen.entry((run.id, run.attempt)).or_default();
        (seen.asked, seen.asked_in) = (Some(self.round), Some(run.state));
    }

    /// Nothing more is to be learned about its jobs in this state.
    pub fn has_read(&mut self, run: &Run) {
        self.seen.entry((run.id, run.attempt)).or_default().read = Some(run.state);
    }
}

impl Seen {
    fn is_due(&self, run: &Run, round: u64, due: JobsDue) -> bool {
        // Those of its jobs that weren't started again keep their old start, so their
        // checks look like those of the attempt before until the jobs are read.
        let is_rerun = due != JobsDue::Ends && run.attempt > 1;
        let is_new = self.asked_in != Some(run.state);
        let is_long_ago = self.asked.is_some_and(|asked| round - asked >= REFUSED);
        match run.state {
            // One that waits can go on, and then wait for something else.
            RunState::Queued | RunState::Running | RunState::WaitingForApproval => {
                due == JobsDue::All || is_rerun && is_new
            }
            // Its workflow has not begun, or nobody knows what this is.
            RunState::ActionRequired | RunState::Other => false,
            // How it ended is worth a last look.
            _ => {
                let is_due = self.went_on || is_rerun && (is_new || is_long_ago);
                is_due && self.read != Some(run.state)
            }
        }
    }
}
