//! What is read from GitHub only while somebody looks at it: when to ask for it,
//! and the last answers.

use jiff::{SignedDuration, Timestamp};
use ratatui::style::Style;

use super::words::{LOADING, age};
use crate::domain::{Changes, Content, FailedJob, Failure, NoLog, PrId, Run, Subject, Talk};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// How often to ask while it is open.
const REFRESH: SignedDuration = SignedDuration::from_secs(20);
/// So many answers are kept for the way back.
const KEPT: usize = 20;

/// The last question about a subject, and what came of it.
#[derive(Debug)]
struct Look {
    at: Subject,
    asked: Timestamp,
    /// With the time that it is from.
    content: Option<(Box<Content>, Timestamp)>,
    /// Why the last question brought nothing.
    problem: Option<String>,
}

impl Look {
    /// A clock that was set back must not put a question off.
    fn is_due(&self, now: Timestamp) -> bool {
        let content = self.content.as_ref().map(|(content, _)| &**content);
        let is_final = matches!(content, Some(Content::Failure(failure)) if failure.is_final());
        let waited = now.duration_since(self.asked);
        let is_time = !(SignedDuration::ZERO..REFRESH).contains(&waited);
        is_time && !is_final
    }
}

#[derive(Debug, Default)]
pub struct Looks {
    /// The one that was asked for last is at the end.
    known: Vec<Look>,
    /// The question on its way.
    open: Option<(u64, Subject)>,
}

impl Looks {
    /// What to ask for now. There is one question at a time, because the engine
    /// answers only the last one for sure.
    pub fn due(&self, wanted: Vec<Subject>, now: Timestamp) -> Option<Subject> {
        let is_coming = |at: &Subject| matches!(&self.open, Some((_, open)) if open == at);
        if wanted.iter().any(is_coming) {
            return None;
        }
        let is_due = |at: &Subject| self.find(at).is_none_or(|look| look.is_due(now));
        wanted.into_iter().find(is_due)
    }

    pub fn ask(&mut self, number: u64, at: Subject, now: Timestamp) {
        let old = self.known.iter().position(|look| look.at == at);
        let old = old.map(|index| self.known.remove(index));
        let look = Look {
            at: at.clone(),
            asked: now,
            content: None,
            problem: None,
        };
        self.known.push(Look {
            asked: now,
            ..old.unwrap_or(look)
        });
        let extra = self.known.len().saturating_sub(KEPT);
        self.known.drain(..extra);
        self.open = Some((number, at));
    }

    pub fn waits_for(&self, number: u64) -> bool {
        self.open.as_ref().is_some_and(|(open, _)| *open == number)
    }

    /// What the question on its way is about.
    pub fn awaited(&self) -> Option<&Subject> {
        self.open.as_ref().map(|(_, at)| at)
    }

    /// Takes the answer to the last question and says whether something reads
    /// differently now. Any other answer is too old.
    pub fn answer(&mut self, number: u64, answer: Result<Box<Content>, String>) -> bool {
        let Some((_, at)) = self.open.take_if(|(open, _)| *open == number) else {
            return false;
        };
        let Some(look) = self.known.iter_mut().find(|look| look.at == at) else {
            return false;
        };
        match answer {
            Ok(content) => {
                let had_problem = look.problem.take().is_some();
                let is_same = matches!(&look.content, Some((old, _)) if *old == content);
                look.content = Some((content, look.asked));
                had_problem || !is_same
            }
            Err(why) => {
                let problem = Some(clean(&why));
                let is_new = look.problem != problem;
                look.problem = problem;
                is_new
            }
        }
    }

    /// Whether the last question about one of these brought nothing.
    pub fn has_failed(&self, wanted: &[Subject]) -> bool {
        let failed = |at| self.find(at).is_some_and(|look| look.problem.is_some());
        wanted.iter().any(failed)
    }

    /// The user doesn't want to wait for the next try of what failed.
    pub fn retry(&mut self) {
        let failed = self.known.iter_mut().filter(|look| look.problem.is_some());
        failed.for_each(|look| look.asked = Timestamp::UNIX_EPOCH);
    }

    /// Nobody will answer any more, so the next question is due at once.
    pub fn forget_question(&mut self) {
        if let Some((_, at)) = self.open.take() {
            self.known
                .retain(|look| look.at != at || look.content.is_some());
        }
    }

    fn find(&self, at: &Subject) -> Option<&Look> {
        self.known.iter().find(|look| look.at == *at)
    }

    fn content(&self, at: &Subject) -> Option<&Content> {
        let (content, _) = self.find(at)?.content.as_ref()?;
        Some(content)
    }

    pub fn changes(&self, pr: &PrId) -> Option<&Changes> {
        match self.content(&Subject::Changes(pr.clone()))? {
            Content::Changes(changes) => Some(changes),
            _ => None,
        }
    }

    pub fn talk(&self, pr: &PrId) -> Option<&Talk> {
        match self.content(&Subject::Talk(pr.clone()))? {
            Content::Talk(talk) => Some(talk),
            _ => None,
        }
    }

    pub fn failure(&self, run: &Run) -> Option<&Failure> {
        match self.content(&failure_of(run))? {
            Content::Failure(failure) => Some(failure),
            _ => None,
        }
    }

    /// What to say about its state: that it comes, or why it is old or missing.
    pub fn state(&self, at: &Subject, now: Timestamp, theme: Theme) -> Option<(String, Style)> {
        let look = self.find(at);
        let content = look.and_then(|look| look.content.as_ref());
        let problem = look.and_then(|look| look.problem.as_ref());
        match (content, problem) {
            (Some(_), None) => None,
            (None, None) => Some((LOADING.into(), theme.dim())),
            (None, Some(why)) => Some((format!("! {why}"), theme.warning())),
            (Some((_, from)), Some(why)) => {
                let age = match age(now, *from).as_str() {
                    "now" => "just now".into(),
                    age => format!("{age} ago"),
                };
                Some((format!("! This is from {age}. {why}"), theme.warning()))
            }
        }
    }
}

pub fn failure_of(run: &Run) -> Subject {
    Subject::Failure {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
    }
}

/// The lines that tell why a run failed.
pub fn lines_of(failure: &Failure) -> Vec<String> {
    if failure.is_workflow_broken {
        return vec!["The workflow file is broken, so no job could start.".into()];
    }
    let of_job = |job: &FailedJob| {
        let log: Vec<String> = job.log.lines.iter().map(|line| line.text.clone()).collect();
        if !log.is_empty() {
            return log;
        }
        let finding = job.finding.iter().flat_map(|finding| finding.text.clone());
        finding.collect()
    };
    failure.jobs.iter().flat_map(of_job).collect()
}

/// What to know about these lines: that they are a guess, or why some are missing.
pub fn notes_of(failure: &Failure) -> Vec<String> {
    let of_job = |job: &FailedJob| {
        let name = clean(&job.name);
        let is_guess = job.finding.as_ref().is_some_and(|finding| !finding.is_sure);
        let guess = is_guess.then(|| format!("This may not be why {name} failed."));
        let missing = job.log.missing.map(|missing| match missing {
            NoLog::Gone => format!("GitHub has deleted the log of {name}."),
            NoLog::StillRunning => format!("{name} still runs, so its log is not complete yet."),
            NoLog::TooLarge => {
                format!("The log of {name} is too large to read all of it. Open it on GitHub.")
            }
            NoLog::Failed => {
                format!("The log of {name} could not be read. cruisectl tries it again.")
            }
        });
        guess.into_iter().chain(missing)
    };
    failure.jobs.iter().flat_map(of_job).collect()
}

#[cfg(test)]
mod tests;
