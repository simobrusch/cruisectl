//! Why checks failed, as far as anybody could read it.

use serde_json::{Value, json};

use super::{PointFacts, Texts, log};
use crate::domain::{FailedJob, Failure, Finding, Log, LogLine, NoLog};

/// In bytes, of all logs in one order. An agent hardly keeps more in mind.
const MOST_LOGS: usize = 64 * 1024;
/// So many jobs have a log. With more, each log would be too small to tell
/// anything, and they mostly fail for the same reason.
const MOST_JOBS: usize = 20;
/// In bytes, of all messages that a program takes for the reason. They have a room
/// of their own, so that a long one never takes the place of the log, by which an
/// agent can see whether it is right.
const MOST_REASONS: usize = 32 * 1024;
/// Of the runs, so many jobs are named and the others are only counted.
const MOST_NAMED: usize = 50;
/// In characters.
const LONGEST_MESSAGE: usize = 4_000;
/// In characters. A step without a name has its commands as one.
const LONGEST_NAME: usize = 200;

const NOT_READ: &str = "Nobody could read why it failed";
const NOT_LISTED: &str = "Other jobs of the run may have failed too, but nobody could read them";
const BROKEN: &str = "GitHub can't read the file of the workflow, so there are no jobs";
const ELSEWHERE: &str = "Its failed jobs are at the other checks";
const NO_NOTES: &str =
    "Nobody could read what GitHub noted about it, which may name another reason";
const FEW: &str = "Only the lines near the error, or the last ones, were read";
const TOO_MANY: &str = "The log was left out, since too many jobs failed";

/// One of [`Open::Check`](crate::domain::work::Open::Check).
pub(super) struct FailedCheck<'a> {
    pub name: &'a str,
    pub run: Option<u64>,
    /// `None` if it is a whole run, or the check of another service.
    pub job: Option<u64>,
}

struct Found<'a> {
    name: &'a str,
    jobs: Vec<&'a FailedJob>,
    /// How many of its jobs aren't named.
    more: usize,
    missing: Vec<&'static str>,
}

/// A room that some texts share. What one leaves over is for the next ones.
struct Room {
    left: usize,
    texts: usize,
}

impl Room {
    fn for_next(&self) -> usize {
        self.left / self.texts.max(1)
    }

    fn take(&mut self, used: usize) {
        self.left = self.left.saturating_sub(used);
        self.texts = self.texts.saturating_sub(1);
    }
}

pub(super) fn told(checks: &[FailedCheck], known: &PointFacts, texts: &Texts) -> Value {
    let mut found: Vec<Found> = (checks.iter())
        .map(|check| look_up(check, checks, known.failures))
        .collect();
    let mut names_left = MOST_NAMED;
    // A check that is a job by itself always has it.
    let runs = (found.iter_mut().zip(checks)).filter(|(_, check)| check.job.is_none());
    for (run, _) in runs {
        let named = run.jobs.len().min(names_left);
        run.more = run.jobs.len() - named;
        run.jobs.truncate(named);
        names_left -= named;
    }
    let count = found.iter().map(|check| check.jobs.len()).sum::<usize>();
    let with_reason = found.iter().flat_map(|check| &check.jobs);
    let mut logs = Room {
        left: MOST_LOGS,
        texts: count.min(MOST_JOBS),
    };
    let mut reasons = Room {
        left: MOST_REASONS,
        texts: with_reason.filter(|job| job.finding.is_some()).count(),
    };
    let mut job = |job: &FailedJob| {
        if logs.texts == 0 {
            return without_log(job, &mut reasons, texts);
        }
        with_log(job, known.logs, &mut logs, &mut reasons, texts)
    };
    let mut check = |found: &Found| {
        let jobs: Vec<Value> = found.jobs.iter().map(|one| job(one)).collect();
        let name = texts.start_of_line(found.name, LONGEST_NAME);
        let mut told = json!({ "check": name, "jobs": jobs });
        if found.more > 0 {
            told["more_jobs"] = found.more.into();
        }
        if !found.missing.is_empty() {
            told["missing"] = json!(found.missing);
        }
        told
    };
    found.iter().map(&mut check).collect()
}

fn look_up<'a>(
    check: &FailedCheck<'a>,
    all: &[FailedCheck],
    failures: &'a [(u64, Failure)],
) -> Found<'a> {
    let mut failures = failures.iter();
    let failure = failures.find(|(run, _)| Some(*run) == check.run);
    let mut found = Found {
        name: check.name,
        jobs: Vec::new(),
        more: 0,
        missing: Vec::new(),
    };
    let Some((_, failure)) = failure else {
        found.missing.push(NOT_READ);
        return found;
    };
    let is_elsewhere = |job: &&FailedJob| all.iter().any(|other| other.job == Some(job.id));
    let jobs = failure.jobs.iter();
    if check.job.is_some() {
        found.jobs = jobs.filter(|job| check.job == Some(job.id)).collect();
        if found.jobs.is_empty() {
            found.missing.push(NOT_READ);
        }
        return found;
    }
    found.jobs = jobs.filter(|job| !is_elsewhere(job)).collect();
    if failure.is_workflow_broken {
        found.missing.push(BROKEN);
    } else if failure.missing.is_some() {
        found.missing.push(NOT_LISTED);
    } else if failure.jobs.is_empty() {
        found.missing.push(NOT_READ);
    } else if found.jobs.is_empty() {
        found.missing.push(ELSEWHERE);
    }
    found
}

fn without_log(job: &FailedJob, reasons: &mut Room, texts: &Texts) -> Value {
    let mut told = named(job, texts);
    if let Some(finding) = job.finding.as_ref().filter(|finding| finding.is_sure) {
        told["probably"] = reason(finding, reasons, texts);
    }
    told["missing"] = json!([TOO_MANY]);
    told
}

fn with_log(
    job: &FailedJob,
    logs: &[(u64, Log)],
    room: &mut Room,
    reasons: &mut Room,
    texts: &Texts,
) -> Value {
    let mut told = named(job, texts);
    let error = job.finding.as_ref();
    let error = error.and_then(|finding| finding.index_in(&job.log.lines));
    let whole = whole_log(job, logs);
    let (log, start) = whole.unwrap_or((&job.log, 0));
    let parts = log::parts(log, error.map(|at| start + at), room.for_next(), texts);
    room.take(parts.size);
    // A guess can only be judged beside the lines that it was made from.
    let has_lines = !parts.lines.is_empty();
    let finding = job.finding.as_ref();
    if let Some(finding) = finding.filter(|finding| has_lines || finding.is_sure) {
        told["probably"] = reason(finding, reasons, texts);
    }
    if has_lines {
        parts.add_to(&mut told);
    }
    let of_log = missing(log, has_lines, texts);
    let of_few = (whole.is_none() && has_lines).then(|| FEW.to_owned());
    let of_notes = job.lacks_notes.then(|| NO_NOTES.to_owned());
    let missing: Vec<String> = (of_log.into_iter()).chain(of_few).chain(of_notes).collect();
    if !missing.is_empty() {
        told["missing"] = missing.into();
    }
    told
}

/// The whole log of the job, and where the few lines of its failure begin in it.
///
/// One without these lines is another log, for example of another attempt. Its
/// error would be at another place, so it isn't used.
fn whole_log<'a>(job: &FailedJob, logs: &'a [(u64, Log)]) -> Option<(&'a Log, usize)> {
    let few = &job.log.lines;
    let start = |lines: &[LogLine]| {
        if few.is_empty() {
            return Some(0);
        }
        lines.windows(few.len()).position(|some| some == few)
    };
    let logs = logs
        .iter()
        .filter(|(id, log)| *id == job.id && !log.is_blank());
    let mut found = logs.filter_map(|(_, log)| Some((log, start(&log.lines)?)));
    found.next()
}

fn named(job: &FailedJob, texts: &Texts) -> Value {
    let mut told = json!({ "job": texts.start_of_line(&job.name, LONGEST_NAME) });
    if let Some(step) = &job.step {
        told["step"] = texts.start_of_line(&step.name, LONGEST_NAME).into();
    }
    told
}

fn reason(finding: &Finding, room: &mut Room, texts: &Texts) -> Value {
    let (mut text, _) = texts.start(&finding.text.join("\n"), LONGEST_MESSAGE);
    let most = room.for_next();
    if text.len() > most + '…'.len_utf8() {
        let mut ends = (0..=most).rev();
        let end = ends.find(|end| text.is_char_boundary(*end));
        text.truncate(end.unwrap_or(0));
        text.push('…');
    }
    room.take(text.len());
    let mut told = json!({ "text": text });
    if let Some(place) = &finding.place {
        told["file"] = texts.line(&place.path).into();
        if let Some(line) = place.line {
            told["line"] = line.into();
        }
    }
    told
}

fn missing(log: &Log, has_lines: bool, texts: &Texts) -> Option<String> {
    let text = match &log.missing {
        Some(NoLog::Gone) => "GitHub has deleted the log",
        Some(NoLog::StillRunning) => "The job still runs, so only its finished steps are here",
        Some(NoLog::TooLarge) => "The log is very long, so only its end was read",
        Some(NoLog::Failed) => "Nobody could read the log",
        Some(NoLog::Refused(why)) => {
            return Some(format!("Nobody could read the log: {}", texts.line(why)));
        }
        None if log.is_empty() => "The log says nothing",
        None if log.lines.is_empty() => "Nobody has read the log",
        None if !has_lines => "The lines that were read say nothing",
        None => return None,
    };
    Some(text.into())
}
