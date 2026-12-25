//! Why the runs failed, and the logs of their jobs.

use crate::domain::{
    FailedJob, FailedStep, Failure, Finding, Job, LineKind, Log, LogLine, NoLog, Run, RunState,
    Source,
};

const DATE_LOG: &str = "\
parse_date_utc FAILED
  expected 2026-03-29T01:00
  got      2026-03-29T02:00";

const CHECKOUT_LOG: &str = "\
Timed out waiting for #pay-button
  after 30s, checkout.spec.ts:88";

pub(super) fn of(run: &Run) -> Failure {
    let failed = run.known_jobs().iter().filter(|job| job.state.has_failed());
    Failure {
        jobs: failed.map(failed_job).collect(),
        is_workflow_broken: false,
        is_running: run.state == RunState::Running,
    }
}

fn failed_job(job: &Job) -> FailedJob {
    let mut steps = job.steps.iter();
    let step = steps.find(|step| step.state == RunState::Failed);
    let log = log(job);
    let finding = (!log.lines.is_empty()).then(|| Finding {
        text: log.lines.iter().map(|line| line.text.clone()).collect(),
        place: None,
        from: Source::Log(0),
        is_sure: true,
    });
    FailedJob {
        id: job.id,
        name: job.name.clone(),
        step: step.map(|step| FailedStep {
            number: step.number,
            name: step.name.clone(),
        }),
        finding,
        log,
    }
}

/// Only the logs of failed jobs are made up.
pub(super) fn log(job: &Job) -> Log {
    let text = match job.name.as_str() {
        "unit tests" if job.state.has_failed() => DATE_LOG,
        "checkout flow" => CHECKOUT_LOG,
        _ => {
            return Log {
                missing: Some(NoLog::Gone),
                ..Log::default()
            };
        }
    };
    let line = |text: &str| LogLine {
        at: None,
        kind: LineKind::Plain,
        text: text.into(),
    };
    Log {
        lines: text.lines().map(line).collect(),
        before: Some(0),
        missing: None,
    }
}
