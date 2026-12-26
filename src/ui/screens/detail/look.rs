//! What the open tab reads from GitHub, or from the engine about works.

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
            (Tab::Agent, _) => {
                let works = subject.works.iter();
                works.map(|work| domain::Subject::Work(work.id)).collect()
            }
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
        let pr = match self.looks.awaited() {
            Some(domain::Subject::Changes(pr)) => Some(pr.clone()),
            _ => None,
        };
        let head = |looks: &Looks| {
            let changes = looks.changes(pr.as_ref()?)?;
            Some(changes.head.clone())
        };
        let before = head(&self.looks);
        let is_new = self.looks.answer(ask, answer);
        let has_moved = before.is_some() && before != head(&self.looks);
        if is_new {
            self.prepared = Prepared::default();
            self.picked.end_selection();
        }
        self.moved.extend(pr.filter(|_| has_moved));
        is_new
    }

    /// What to tell the user about the changes in front, once: they may have been
    /// elsewhere when new commits came.
    pub fn news(&mut self) -> Option<String> {
        let pr = self.pr.as_ref().filter(|_| self.tab == Tab::Changes)?;
        let is_new = self.moved.remove(pr);
        is_new.then(|| format!("#{} has new commits. These are its changes now.", pr.number))
    }
}
