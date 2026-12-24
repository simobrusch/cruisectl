//! What the open tab reads from GitHub.

use super::{Detail, Prepared, Subject, Tab};
use crate::domain::{self, Content, Run, Snapshot};
use crate::ui::screens::looks::{Looks, failure_of};

impl Detail {
    /// Nobody will answer any more.
    pub fn forget_questions(&mut self) {
        if let Some(reading) = &mut self.reading {
            reading.forget_question();
        }
        self.looks.forget_question();
    }

    /// What the open tab shows that is too long for a snapshot.
    pub fn looks_at(&self, s: &Snapshot) -> Vec<domain::Subject> {
        let Some(subject) = Subject::find(&self.item, s) else {
            return Vec::new();
        };
        let failures = |runs: Vec<&Run>| {
            let failed = runs.into_iter().filter(|run| run.state.has_failed());
            failed.map(failure_of).collect()
        };
        let pr = self.shown_pr(&subject).map(|(_, pr)| pr);
        match (self.tab, pr) {
            (Tab::Changes, Some(pr)) => vec![domain::Subject::Changes(pr.id.clone())],
            (Tab::Review, Some(pr)) => vec![domain::Subject::Talk(pr.id.clone())],
            (Tab::Checks, Some(pr)) => failures(subject.runs_of(pr).0),
            (Tab::Checks, None) => failures(subject.run.into_iter().collect()),
            _ => Vec::new(),
        }
    }

    pub(in crate::ui) fn looks(&self) -> &Looks {
        &self.looks
    }

    pub(in crate::ui) fn looks_mut(&mut self) -> &mut Looks {
        &mut self.looks
    }

    /// Takes what the engine read, and says whether the page reads differently.
    pub fn take_look(&mut self, ask: u64, answer: Result<Box<Content>, String>) -> bool {
        let head = |detail: &Self| detail.changes().map(|changes| changes.head.clone());
        let before = head(self);
        let is_new = self.looks.answer(ask, answer);
        if is_new {
            self.prepared = Prepared::default();
            self.picked.end_selection();
        }
        let has_moved = before.is_some() && before != head(self);
        if let Some(pr) = self.pr.as_ref().filter(|_| has_moved) {
            let text = format!("#{} has new commits. These are its changes now.", pr.number);
            self.notice = Some(text);
        }
        is_new
    }
}
