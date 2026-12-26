//! Why checks failed, as far as anybody could read it.

use serde_json::{Value, json};

use super::{PointFacts, Texts, log};
use crate::domain::{FailedJob, Failure, Finding, Log, LogLine, NoLog};

/// In bytes, of all logs in one order. An agent hardly keeps more in mind.
const MOST_LOGS: usize = 64 * 1024;
/// So many jobs have a log. With more, each log would be too small to tell
/// anything, and they mostly fail for the same reason.
const MOST_JOBS: usize = 20;
/// In characters.
const LONGEST_MESSAGE: usize = 4_000;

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
    missing: Vec<&'static str>,
}

pub(super) fn told(checks: &[FailedCheck], known: &PointFacts, texts: &Texts) -> Value {
    let found: Vec<Found> = (checks.iter())
        .map(|check| look_up(check, checks, known.failures))
        .collect();
    let count = found.iter().map(|check| check.jobs.len()).sum::<usize>();
    let mut jobs_left = count.min(MOST_JOBS);
    let mut room_left = MOST_LOGS;
    let mut job = |job: &FailedJob| {
        if jobs_left == 0 {
            return without_log(job, texts);
        }
        // What one leaves over is for the next ones.
        let (told, used) = with_log(job, known.logs, room_left / jobs_left, texts);
        jobs_left -= 1;
        room_left -= used;
        told
    };
    let mut check = |found: &Found| {
        let jobs: Vec<Value> = found.jobs.iter().map(|one| job(one)).collect();
        let mut told = json!({ "check": texts.line(found.name), "jobs": jobs });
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

fn without_log(job: &FailedJob, texts: &Texts) -> Value {
    let mut told = named(job, texts);
    if let Some(finding) = job.finding.as_ref().filter(|finding| finding.is_sure) {
        told["probably"] = reason(finding, texts);
    }
    told["missing"] = json!([TOO_MANY]);
    told
}

/// Also how many bytes of its log are in it.
fn with_log(job: &FailedJob, logs: &[(u64, Log)], room: usize, texts: &Texts) -> (Value, usize) {
    let mut told = named(job, texts);
    let error = job.finding.as_ref();
    let error = error.and_then(|finding| finding.index_in(&job.log.lines));
    let whole = whole_log(job, logs);
    let (log, start) = whole.unwrap_or((&job.log, 0));
    let parts = log::parts(log, error.map(|at| start + at), room, texts);
    // A guess can only be judged beside the lines that it was made from.
    let has_lines = !parts.lines.is_empty();
    let finding = job.finding.as_ref();
    if let Some(finding) = finding.filter(|finding| has_lines || finding.is_sure) {
        told["probably"] = reason(finding, texts);
    }
    let used = parts.size;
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
    (told, used)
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
    let mut told = json!({ "job": texts.line(&job.name) });
    if let Some(step) = &job.step {
        told["step"] = texts.line(&step.name).into();
    }
    told
}

fn reason(finding: &Finding, texts: &Texts) -> Value {
    let (text, _) = texts.start(&finding.text.join("\n"), LONGEST_MESSAGE);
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
