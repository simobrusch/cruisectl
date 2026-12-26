//! What is read from GitHub only while somebody looks at it: when to ask for it,
//! and the last answers.

use jiff::{SignedDuration, Timestamp};
use ratatui::style::Style;

use super::words::{LOADING, age};
use crate::domain::work::{WorkId, WorkPage};
use crate::domain::{
    Changes, Content, FailedJob, Failure, FilePlace, Log, NoJobs, NoLog, PrId, Run, Subject, Talk,
};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// How often to ask while it is open.
const REFRESH: SignedDuration = SignedDuration::from_secs(20);
/// So many answers are kept for the way back.
const KEPT: usize = 20;
/// Of whole logs, which can be large.
const KEPT_LOGS: usize = 3;

pub const BROKEN: &str = "The workflow file is broken, so no job could start.";
pub const NO_NOTES: &str = "What GitHub noted about this job could not be read, and may name another \
                            reason. cruisectl tries it again.";
pub const NO_FAILED_JOB: &str = "GitHub names no job that failed.";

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
        let is_final = match content {
            Some(Content::Failure(failure)) => failure.is_final(),
            Some(Content::Log(log)) => log.is_final(),
            _ => false,
        };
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
        self.drop_logs();
        self.open = Some((number, at));
    }

    /// Only the newest logs stay.
    fn drop_logs(&mut self) {
        let is_log = |look: &Look| matches!(look.at, Subject::Log { .. });
        let logs = self.known.iter().filter(|look| is_log(look)).count();
        let mut extra = logs.saturating_sub(KEPT_LOGS);
        self.known.retain(|look| {
            let goes = extra > 0 && is_log(look);
            extra -= usize::from(goes);
            !goes
        });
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

    /// Something was done about it, so what is here is old, and so is an answer that is on
    /// its way.
    pub fn read_again(&mut self, at: &Subject) {
        if self.awaited() == Some(at) {
            self.forget_question();
        }
        if let Some(look) = self.known.iter_mut().find(|look| look.at == *at) {
            look.asked = Timestamp::UNIX_EPOCH;
        }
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

    pub fn log(&self, at: &Subject) -> Option<&Log> {
        match self.content(at)? {
            Content::Log(log) => Some(log),
            _ => None,
        }
    }

    pub fn work(&self, work: WorkId) -> Option<&WorkPage> {
        match self.content(&Subject::Work(work))? {
            Content::Work(page) => Some(page),
            _ => None,
        }
    }

    /// When the content was asked for that is here.
    pub fn read_at(&self, at: &Subject) -> Option<Timestamp> {
        let (_, read) = self.find(at)?.content.as_ref()?;
        Some(*read)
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

/// The reason why a job failed, in a few lines.
#[derive(Debug, PartialEq, Eq)]
pub struct Reason {
    pub title: String,
    /// The file and the line.
    pub place: Option<String>,
    pub lines: Vec<String>,
    /// How many lines come before these, if they are only the last ones of a log
    /// because nobody found a message in it.
    pub before: Option<u64>,
    /// Why something is missing.
    pub notes: Vec<String>,
}

/// Why each job failed, as far as anyone looked. The first one is mostly the
/// reason for the others.
pub fn reasons(failure: &Failure) -> Vec<Reason> {
    let alone = |text: &str| Reason {
        title: "Why it failed".into(),
        place: None,
        lines: vec![text.into()],
        before: None,
        notes: Vec::new(),
    };
    if failure.is_workflow_broken {
        return vec![alone(BROKEN)];
    }
    if failure.jobs.is_empty() && !failure.is_running {
        return vec![alone(NO_FAILED_JOB)];
    }
    failure.jobs.iter().filter_map(reason).collect()
}

/// What to know about jobs that nobody read.
pub fn missing_jobs(failure: &Failure) -> Option<&'static str> {
    Some(match failure.missing? {
        NoJobs::Failed => {
            "GitHub didn't send all jobs, so another one may have failed first. \
             cruisectl tries it again."
        }
        NoJobs::TooMany => {
            "This run has too many jobs to read all of them, so another one may have \
             failed first. Open it on GitHub."
        }
    })
}

/// `None` if nobody looked for one.
fn reason(job: &FailedJob) -> Option<Reason> {
    let name = clean(&job.name);
    let log = &job.log;
    let of_log = log.missing.as_ref().map(|missing| match missing {
        NoLog::Gone => format!("The log of {name} is no longer available."),
        NoLog::StillRunning => format!("{name} still runs, so its log is not complete yet."),
        NoLog::TooLarge => {
            format!("The log of {name} is too large to read all of it. Open it on GitHub.")
        }
        NoLog::Failed => {
            format!("The log of {name} could not be read. cruisectl tries it again.")
        }
        NoLog::Refused(why) => format!("The log of {name} can't be read. {}", clean(why)),
    });
    let is_empty = job.finding.is_none() && log.is_empty();
    let is_empty = is_empty.then(|| format!("The log of {name} is empty."));
    let lacks_notes = job.lacks_notes.then(|| NO_NOTES.into());
    let notes: Vec<String> = [of_log, is_empty, lacks_notes]
        .into_iter()
        .flatten()
        .collect();
    let (title, place, lines) = match &job.finding {
        Some(finding) => {
            let why = if finding.is_sure {
                "Why"
            } else {
                "Probably why"
            };
            let title = format!("{why} {name} failed");
            let place = finding.place.as_ref().map(place);
            (title, place, finding.text.clone())
        }
        None => {
            let lines = log.lines.iter().filter(|_| !log.is_blank());
            let lines: Vec<String> = lines.map(|line| line.text.clone()).collect();
            let end = if lines.is_empty() {
                "Log"
            } else {
                "End of the log"
            };
            (format!("{end} of {name}"), None, lines)
        }
    };
    (!lines.is_empty() || !notes.is_empty()).then(|| Reason {
        title,
        place,
        lines,
        before: job.finding.is_none().then(|| log.before.unwrap_or(0)),
        notes,
    })
}

pub fn place(place: &FilePlace) -> String {
    let path = clean(&place.path);
    match place.line {
        Some(line) => format!("{path}:{line}"),
        None => path,
    }
}

#[cfg(test)]
mod tests;
