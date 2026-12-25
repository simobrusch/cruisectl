//! What of a run to start again.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;

use super::list::{Entry, List};
use super::page::{Page, hint};
use crate::domain::{Deed, RerunWhat, Run, RunState, in_quotes};
use crate::ui::forms::{Form, FormStep};
use crate::ui::screens::View;
use crate::ui::screens::words::run_word;
use crate::ui::text::clean;

const FAILED: &str = "failed";
const ALL: &str = "all";
const NO_JOBS: &str = "Its jobs aren't known yet, so none can be chosen alone.";
/// So many letters of a commit are enough to tell it from others.
const SHORT: usize = 7;

#[derive(Debug)]
pub struct AgainForm {
    repo: String,
    run: u64,
    attempt: u32,
    title: String,
    about: Vec<String>,
    list: List,
}

impl AgainForm {
    pub fn new(run: &Run) -> Self {
        let jobs = run.known_jobs();
        let has_failed = |state: RunState| state.has_failed();
        let some_failed = has_failed(run.state) || jobs.iter().any(|job| has_failed(job.state));
        let failed = some_failed.then(|| Entry::new(FAILED, "The failed jobs", ""));
        let jobs = jobs
            .iter()
            .map(|job| Entry::new(&job.id.to_string(), &job.name, run_word(job.state)));
        let entries = failed.into_iter().chain([Entry::new(ALL, "All jobs", "")]);
        let commit: String = clean(&run.head.0).chars().take(SHORT).collect();
        let commit = format!(
            "This is run {}, attempt {}. It uses the same commit as before, {commit}, even if \
             there are newer ones. Jobs that need a chosen one run again too.",
            run.id, run.attempt
        );
        let no_jobs = run.jobs.is_none().then(|| NO_JOBS.to_string());
        Self {
            repo: run.repo.clone(),
            run: run.id,
            attempt: run.attempt,
            title: format!(
                "Run {} in {} on {} again?",
                in_quotes(&run.workflow),
                clean(&run.repo),
                in_quotes(&run.branch)
            ),
            about: [commit].into_iter().chain(no_jobs).collect(),
            list: List::new(entries.chain(jobs).collect()),
        }
    }

    fn send(&self) -> FormStep {
        let Some(entry) = self.list.chosen() else {
            return FormStep::Stay;
        };
        let what = match entry.id.as_str() {
            FAILED => RerunWhat::Failed,
            ALL => RerunWhat::All,
            job => match job.parse() {
                Ok(job) => RerunWhat::Job(job),
                Err(_) => return FormStep::Stay,
            },
        };
        let rerun = Deed::Rerun {
            repo: self.repo.clone(),
            run: self.run,
            attempt: self.attempt,
            what,
        };
        FormStep::Send(Box::new(rerun.into()))
    }
}

impl Form for AgainForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let again = self.list.chosen();
        let again = again.map(|_| hint("Enter", "Run again", KeyCode::Enter));
        let others = [
            hint("\u{2193}", "Down", KeyCode::Down),
            hint("\u{2191}", "Up", KeyCode::Up),
            hint("Esc", "Cancel", KeyCode::Esc),
        ];
        let hints: Vec<_> = again.into_iter().chain(others).collect();
        let page = Page {
            title: &self.title,
            about: &self.about,
            problem: None,
            hints: &hints,
        };
        let list = page.draw(frame, area, view);
        self.list.draw(frame, list, view);
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        match key.code {
            KeyCode::Esc => FormStep::Close,
            KeyCode::Enter => self.send(),
            _ => {
                self.list.on_key(key);
                FormStep::Stay
            }
        }
    }

    fn on_choice(&mut self, id: &str, is_double: bool) -> FormStep {
        if self.list.choose(id) && is_double {
            return self.send();
        }
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.list.on_point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.list.on_paste(text);
    }
}
