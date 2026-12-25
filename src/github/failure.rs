//! Why a run failed, and the logs of its jobs.

use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use tokio::time::Instant;

use super::error::{Failed, read_failed};
use super::first_error::{Annotation, Level, first_error};
use super::found::Found;
use super::line::WHOLE_READ_OF_USER;
use super::log_text::{log_lines, tidy};
use super::pages::Page;
use super::reader::Reader;
use super::runs::raw::{RawJob, state};
use crate::domain::{
    FailedJob, FailedStep, Failure, Finding, Job, LineKind, Log, LogLine, NoLog, RunState, Source,
};
use crate::http::aside::aside;
use crate::http::web;

const PER_PAGE: (&str, &str) = ("per_page", "100");
const MOST_JOBS: usize = 1000;
/// So many jobs are read in full. The first one is mostly the reason for the
/// others, and each costs two requests.
const MOST_READ: usize = 3;
/// Of a log, in bytes. A job ends soon after it failed, so the end matters.
const MOST_OF_LOG: u64 = 2 * 1024 * 1024;
/// A log has to go through a socket at once, with room for times and quotes.
const MOST_ROWS: usize = 50_000;
/// In bytes.
const MOST_TEXT: usize = 4 * 1024 * 1024;
/// So many lines are shown before the message, and as many after it.
const AROUND: usize = 10;
/// GitHub takes a while to put a log where it can be read. Only after that, a
/// missing one is gone.
const UNTIL_READY: SignedDuration = SignedDuration::from_mins(10);

/// An attempt to run a workflow, which can end without a single job.
#[derive(Deserialize)]
struct RawAttempt {
    status: Option<String>,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct RawNote {
    path: Option<String>,
    start_line: Option<u32>,
    annotation_level: Option<String>,
    title: Option<String>,
    message: Option<String>,
}

/// If nothing changed since the last look, this costs none of the limit.
pub(super) async fn read(
    on: &Reader,
    repo: &str,
    run: u64,
    attempt: u32,
) -> Result<Failure, Failed> {
    let on = on.until(Instant::now() + WHOLE_READ_OF_USER);
    let asking = Asking::new(&on, repo)?;
    let (run, attempt) = (run.to_string(), attempt.to_string());
    let at = ["actions", "runs", &run, "attempts", &attempt];
    let state = asking.state(&at).await?;
    let (jobs, is_whole) = asking.jobs(&[&at[..], &["jobs"]].concat()).await?;
    let has_jobs = !jobs.is_empty();
    let is_running = matches!(
        state,
        RunState::Queued | RunState::Running | RunState::WaitingForApproval
    );
    let mut failed: Vec<JobAt> = jobs.into_iter().filter(JobAt::has_failed).collect();
    if failed.is_empty() && has_jobs && !is_whole {
        let text = "GitHub didn't send all jobs of this run. Try again, or open it on GitHub.";
        return Err(Failed::NoAnswer(text.into()));
    }
    // One that still runs has no end yet.
    failed.sort_by_key(|job| (job.ended.is_none(), job.ended, job.job.id));
    let mut read = Vec::new();
    for (index, job) in failed.iter().enumerate() {
        read.push(if index < MOST_READ {
            asking.failed_job(job).await?
        } else {
            job.unread()
        });
    }
    Ok(Failure {
        jobs: read,
        is_workflow_broken: !has_jobs && state.has_failed(),
        is_running,
    })
}

/// Without a step, all of the job.
pub(super) async fn log(
    on: &Reader,
    repo: &str,
    _run: u64,
    job: u64,
    step: Option<u32>,
) -> Result<Log, Failed> {
    let on = on.until(Instant::now() + WHOLE_READ_OF_USER);
    let asking = Asking::new(&on, repo)?;
    if let Some(raw) = asking.log(job, step).await? {
        return parsed(raw, |lines| lines).await;
    }
    let id = job.to_string();
    let job = asking.get::<RawJob>(&["actions", "jobs", &id]).await?;
    let job = JobAt::of(value(&job));
    let why = job.why_no_log();
    if step.is_none() && why == NoLog::StillRunning {
        return asking.finished_steps(&job.job).await;
    }
    Ok(missing(why))
}

/// A job, and when it ended.
struct JobAt {
    job: Job,
    ended: Option<Timestamp>,
}

impl JobAt {
    fn of(raw: &RawJob) -> Self {
        Self {
            job: raw.to_job(true),
            ended: raw.completed_at,
        }
    }

    fn is_over(&self) -> bool {
        !matches!(self.job.state, RunState::Queued | RunState::Running)
    }

    /// One that still runs has already failed if a step did.
    fn has_failed(&self) -> bool {
        self.job.state.has_failed()
            || self.job.state == RunState::Running && self.failed_step().is_some()
    }

    /// A job that took too long was stopped in the middle of a step.
    fn failed_step(&self) -> Option<FailedStep> {
        let mut steps = self.job.steps.iter();
        let first = steps.clone().find(|step| step.state.has_failed());
        let stopped = || {
            let is_stopped = |state| state == RunState::Cancelled && self.job.state.has_failed();
            steps.find(|step| is_stopped(step.state))
        };
        let step = first.or_else(stopped)?;
        Some(FailedStep {
            number: step.number,
            name: tidy(&step.name),
        })
    }

    fn why_no_log(&self) -> NoLog {
        let age = self.ended.map(|end| Timestamp::now().duration_since(end));
        if !self.is_over() {
            NoLog::StillRunning
        } else if age.is_some_and(|age| age < UNTIL_READY) {
            NoLog::Failed
        } else {
            NoLog::Gone
        }
    }

    fn unread(&self) -> FailedJob {
        FailedJob {
            id: self.job.id,
            name: tidy(&self.job.name),
            step: self.failed_step(),
            finding: None,
            log: Log::default(),
        }
    }
}

/// The bytes of a log, or of its end.
#[derive(Default)]
struct RawLog {
    bytes: Vec<u8>,
    is_cut: bool,
}

struct Asking<'a> {
    on: &'a Reader,
    owner: &'a str,
    name: &'a str,
}

impl<'a> Asking<'a> {
    fn new(on: &'a Reader, repo: &'a str) -> Result<Self, Failed> {
        let owner_and_name = repo.split_once('/');
        let refused = || Failed::Refused("This repo has no owner.".into());
        let (owner, name) = owner_and_name.ok_or_else(refused)?;
        Ok(Self { on, owner, name })
    }

    fn parts<'b>(&'b self, below: &[&'b str]) -> Vec<&'b str> {
        [&["repos", self.owner, self.name], below].concat()
    }

    async fn get<T>(&self, below: &[&str]) -> Result<Arc<Found<T>>, Failed>
    where
        T: for<'de> Deserialize<'de> + Send + Sync + 'static,
    {
        let answer = self.on.get(&self.parts(below), &[]).await?;
        Ok(answer.into_inner())
    }

    async fn state(&self, at: &[&str]) -> Result<RunState, Failed> {
        let attempt = self.get::<RawAttempt>(at).await?;
        let attempt = value(&attempt);
        Ok(state(
            attempt.status.as_deref(),
            attempt.conclusion.as_deref(),
        ))
    }

    /// The jobs, and whether these are all.
    async fn jobs(&self, at: &[&str]) -> Result<(Vec<JobAt>, bool), Failed> {
        let parts = self.parts(at);
        let first = self.on.get::<Page<RawJob>>(&parts, &[PER_PAGE]).await?;
        if let Found::Whole(Page(jobs)) = &*first.into_inner() {
            return Ok((jobs.iter().map(JobAt::of).collect(), true));
        }
        let jobs = self.on.pages::<RawJob>(&parts, &[PER_PAGE], MOST_JOBS);
        let (jobs, missing) = jobs.await?.split();
        Ok((jobs.iter().map(JobAt::of).collect(), missing.is_none()))
    }

    /// An error means that the other jobs would fail in the same way. All else that
    /// can't be read is a part of the answer.
    async fn failed_job(&self, job: &JobAt) -> Result<FailedJob, Failed> {
        let id = job.job.id.to_string();
        let kept_at = self.parts(&["actions", "jobs", &id, "failure"]);
        if let Some(known) = self.on.kept::<FailedJob>(&kept_at, "") {
            return Ok(known.as_ref().clone());
        }
        let unread = job.unread();
        let notes = or_end(self.notes(&id).await)?;
        let step = unread.step.as_ref().map(|step| step.number);
        let raw = or_end(self.log(job.job.id, step).await)?;
        let has_all_notes = notes.is_ok();
        let notes = notes.unwrap_or_default();
        let (finding, mut log) = match raw {
            Ok(Some(raw)) => judged(notes, raw).await?,
            Ok(None) => (first_error(&notes, None), missing(job.why_no_log())),
            Err(_) => (first_error(&notes, None), missing(NoLog::Failed)),
        };
        // One of the notes may have said why.
        if !has_all_notes && finding.is_none() {
            log.missing = Some(NoLog::Failed);
        }
        let read = FailedJob {
            finding,
            log,
            ..unread
        };
        let is_final = !matches!(read.log.missing, Some(NoLog::Failed | NoLog::StillRunning));
        if job.is_over() && has_all_notes && is_final {
            let texts = read.log.lines.iter().map(|line| line.text.len());
            let size = texts.sum::<usize>() + read.log.lines.len() * size_of::<LogLine>();
            self.on.keep(&kept_at, "", Arc::new(read.clone()), size);
        }
        Ok(read)
    }

    /// Empty if the login may not read them: tokens for single repos never may.
    async fn notes(&self, job: &str) -> Result<Vec<Annotation>, Failed> {
        let parts = self.parts(&["check-runs", job, "annotations"]);
        let notes = self.on.get::<Page<RawNote>>(&parts, &[PER_PAGE]).await;
        match notes {
            Ok(notes) => Ok(value(&notes.into_inner()).0.iter().map(note).collect()),
            Err(Failed::MissingRight { .. } | Failed::NotFound) => Ok(Vec::new()),
            Err(other) => Err(other),
        }
    }

    /// `None` if GitHub doesn't have it. It has the log of a step also while the job
    /// still runs. If that one is missing, the job's holds the same lines.
    async fn log(&self, job: u64, step: Option<u32>) -> Result<Option<RawLog>, Failed> {
        let job = job.to_string();
        if let Some(step) = step {
            let step = step.to_string();
            let at = ["actions", "jobs", &job, "steps", &step, "logs"];
            if let Some(raw) = self.raw_log(&at).await? {
                return Ok(Some(raw));
            }
        }
        self.raw_log(&["actions", "jobs", &job, "logs"]).await
    }

    /// The first part also tells how large the log is. Most are smaller than that.
    async fn raw_log(&self, at: &[&str]) -> Result<Option<RawLog>, Failed> {
        let parts = self.parts(at);
        let part = |range| self.on.log(&parts, Some(range));
        let first = match part(0..MOST_OF_LOG).await {
            Ok(first) => first,
            Err(Failed::NotFound) => return Ok(None),
            // The host doesn't know parts, so nobody waits for the end.
            Err(failed) if failed == read_failed(web::Failure::TooLarge) => {
                let bytes = Vec::new();
                let is_cut = true;
                return Ok(Some(RawLog { bytes, is_cut }));
            }
            Err(failed) => return Err(failed),
        };
        let size = first.size;
        if size <= MOST_OF_LOG {
            let bytes = first.bytes;
            let is_cut = false;
            return Ok(Some(RawLog { bytes, is_cut }));
        }
        drop(first);
        let mut bytes = part(size - MOST_OF_LOG..size).await?.bytes;
        // It begins in the middle of a line.
        let end = bytes.iter().position(|byte| *byte == b'\n');
        bytes.drain(..end.map_or(0, |end| end + 1));
        let is_cut = true;
        Ok(Some(RawLog { bytes, is_cut }))
    }

    /// The logs of the finished steps, one after another. The whole log is there
    /// only once the job is over.
    async fn finished_steps(&self, job: &Job) -> Result<Log, Failed> {
        let is_finished = |state| {
            let has_no_log = matches!(
                state,
                RunState::Queued | RunState::Running | RunState::Skipped
            );
            !has_no_log
        };
        let id = job.id.to_string();
        let (mut logs, mut size, mut is_cut) = (Vec::new(), 0, false);
        // From the last one, because the newest lines matter most.
        for step in job
            .steps
            .iter()
            .filter(|step| is_finished(step.state))
            .rev()
        {
            if size as u64 >= MOST_OF_LOG {
                is_cut = true;
                break;
            }
            let number = step.number.to_string();
            let at = ["actions", "jobs", &id, "steps", &number, "logs"];
            let kept_at = self.parts(&at);
            let raw = match self.on.kept::<RawLog>(&kept_at, "") {
                Some(known) => known,
                None => {
                    let Some(raw) = self.raw_log(&at).await? else {
                        logs.push((tidy(&step.name), None));
                        continue;
                    };
                    let raw = Arc::new(raw);
                    self.on.keep(&kept_at, "", raw.clone(), raw.bytes.len());
                    raw
                }
            };
            size += raw.bytes.len();
            is_cut |= raw.is_cut;
            logs.push((tidy(&step.name), Some(raw)));
        }
        let work = move || {
            let line = |kind, text| LogLine {
                at: None,
                kind,
                text,
            };
            let lines = logs.into_iter().rev().flat_map(|(name, raw)| {
                let lines = raw.map_or_else(
                    || {
                        vec![line(
                            LineKind::Notice,
                            "GitHub doesn't have this log yet.".into(),
                        )]
                    },
                    |raw| log_lines(&raw.bytes),
                );
                [line(LineKind::Group, name)].into_iter().chain(lines)
            });
            fitting(lines.collect(), is_cut)
        };
        let log = aside(size, work).await.ok_or_else(stopping)?;
        Ok(Log {
            missing: Some(NoLog::StillRunning),
            ..log
        })
    }
}

/// Why the job failed, and the lines around the message, or the last ones if there
/// is none.
async fn judged(notes: Vec<Annotation>, raw: RawLog) -> Result<(Option<Finding>, Log), Failed> {
    parsed(raw, move |log| {
        let is_cut = log.missing.is_some();
        // Without lines, the notes stand alone.
        let lines = Some(&log.lines[..]).filter(|lines| !lines.is_empty());
        let mut finding = first_error(&notes, lines);
        let at = finding.as_ref();
        let at = at.and_then(|finding| finding.index_in(&log.lines));
        let end = at.map_or(log.lines.len(), |at| log.lines.len().min(at + AROUND + 1));
        let start = at.map_or(end.saturating_sub(2 * AROUND), |at| {
            at.saturating_sub(AROUND)
        });
        if let Some(finding) = &mut finding
            && let Source::Log(at) = &mut finding.from
        {
            *at -= start;
            // The first message may stand in the lines that are missing.
            finding.is_sure &= !is_cut;
        }
        let shown = Log {
            lines: log.lines[start..end].to_vec(),
            before: log.before.map(|before| before + start as u64),
            missing: log.missing,
        };
        (finding, shown)
    })
    .await
}

/// What `work` makes of the log.
async fn parsed<T: Send + 'static>(
    raw: RawLog,
    work: impl FnOnce(Log) -> T + Send + 'static,
) -> Result<T, Failed> {
    let size = raw.bytes.len();
    let work = move || work(fitting(log_lines(&raw.bytes), raw.is_cut));
    aside(size, work).await.ok_or_else(stopping)
}

/// The last lines of a log, as many as fit into one message.
fn fitting(mut lines: Vec<LogLine>, mut is_cut: bool) -> Log {
    let mut text = 0;
    let has_room = |(index, line): &(usize, &LogLine)| {
        text += line.text.len();
        // This note would only repeat that the log is cut.
        *index < MOST_ROWS && text <= MOST_TEXT && line.kind != LineKind::Cut
    };
    let count = lines.iter().rev().enumerate().take_while(has_room).count();
    let extra = lines.len() - count;
    lines.drain(..extra);
    is_cut |= extra > 0;
    Log {
        lines,
        before: (!is_cut).then_some(0),
        missing: is_cut.then_some(NoLog::TooLarge),
    }
}

fn missing(why: NoLog) -> Log {
    Log {
        missing: Some(why),
        ..Log::default()
    }
}

fn note(raw: &RawNote) -> Annotation {
    let text = |text: &Option<String>| text.clone().unwrap_or_default();
    Annotation {
        path: text(&raw.path),
        line: raw.start_line,
        level: match raw.annotation_level.as_deref() {
            Some("failure") => Level::Failure,
            Some("warning") => Level::Warning,
            _ => Level::Notice,
        },
        title: text(&raw.title),
        message: text(&raw.message),
    }
}

/// An error on the outside ends the whole look: every other question would get the
/// same answer.
fn or_end<T>(answer: Result<T, Failed>) -> Result<Result<T, Failed>, Failed> {
    match answer {
        Err(all @ (Failed::Login(_) | Failed::Limit { .. } | Failed::Offline)) => Err(all),
        answer => Ok(answer),
    }
}

fn stopping() -> Failed {
    Failed::NoAnswer("cruisectl is stopping.".into())
}

fn value<T>(found: &Found<T>) -> &T {
    let (Found::Whole(value) | Found::Part(value, _)) = found;
    value
}
