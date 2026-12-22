//! The pipeline runs.

use jiff::Timestamp;

use super::{REPO, ago};
use crate::domain::{Job, PrId, Run, RunState};

const DATE_LOG: &str = "\
parse_date_utc FAILED
  expected 2026-03-29T01:00
  got      2026-03-29T02:00
";

const CHECKOUT_LOG: &str = "\
Timed out waiting for #pay-button
  after 30s, checkout.spec.ts:88
";

pub(super) fn runs(now: Timestamp) -> Vec<Run> {
    vec![
        failed_ci(now),
        nightly(now),
        production(now),
        running_ci(now),
        passed_ci(now),
        staging(now),
    ]
}

/// A run on the main branch.
fn run(id: u64, workflow: &str, state: RunState, at: Timestamp, jobs: Vec<Job>) -> Run {
    Run {
        id,
        repo: REPO.into(),
        workflow: workflow.into(),
        branch: "main".into(),
        pr: None,
        state,
        jobs,
        at,
        log_excerpt: String::new(),
    }
}

/// The run of the CI workflow for a pull request.
fn ci(id: u64, number: u32, branch: &str, state: RunState, at: Timestamp, jobs: Vec<Job>) -> Run {
    Run {
        branch: branch.into(),
        pr: Some(PrId {
            repo: REPO.into(),
            number,
        }),
        ..run(id, "CI", state, at, jobs)
    }
}

fn job(name: &str, state: RunState, seconds: Option<u32>) -> Job {
    Job {
        name: name.into(),
        state,
        seconds,
    }
}

fn passed(name: &str, seconds: u32) -> Job {
    job(name, RunState::Passed, Some(seconds))
}

fn failed_ci(now: Timestamp) -> Run {
    let jobs = vec![
        passed("build", 130),
        passed("lint", 31),
        job("unit tests", RunState::Failed, Some(182)),
        job("integration", RunState::Cancelled, None),
    ];
    let branch = "PAY-148-fix-date-parsing";
    Run {
        log_excerpt: DATE_LOG.into(),
        ..ci(1, 90, branch, RunState::Failed, ago(now, 4), jobs)
    }
}

fn nightly(now: Timestamp) -> Run {
    let jobs = vec![
        passed("set up", 45),
        job("checkout flow", RunState::Failed, Some(520)),
    ];
    Run {
        log_excerpt: CHECKOUT_LOG.into(),
        ..run(2, "Nightly e2e", RunState::Failed, ago(now, 6 * 60), jobs)
    }
}

fn production(now: Timestamp) -> Run {
    let waiting = RunState::WaitingForApproval;
    let jobs = vec![
        passed("build image", 200),
        passed("deploy staging", 108),
        passed("smoke tests", 52),
        job("deploy production", waiting, None),
    ];
    Run {
        branch: "v2.14.0".into(),
        ..run(3, "Deploy production", waiting, ago(now, 25), jobs)
    }
}

fn running_ci(now: Timestamp) -> Run {
    let jobs = vec![
        passed("build", 124),
        job("unit tests", RunState::Running, None),
        job("integration", RunState::Queued, None),
        job("security scan", RunState::Queued, None),
    ];
    let branch = "PAY-139-rename-export-columns";
    ci(4, 85, branch, RunState::Running, ago(now, 3), jobs)
}

fn passed_ci(now: Timestamp) -> Run {
    let jobs = [
        ("build", 130),
        ("unit tests", 222),
        ("lint", 31),
        ("security scan", 65),
        ("format", 12),
        ("type check", 48),
        ("integration", 205),
        ("contract tests", 74),
        ("migrations", 39),
        ("API docs", 27),
        ("licenses", 18),
        ("container image", 160),
        ("smoke tests", 52),
        ("coverage", 90),
    ];
    let jobs = jobs.map(|(name, seconds)| passed(name, seconds)).to_vec();
    let branch = "PAY-142-retry-webhooks";
    ci(5, 88, branch, RunState::Passed, ago(now, 34), jobs)
}

fn staging(now: Timestamp) -> Run {
    let jobs = vec![passed("build image", 200), passed("deploy staging", 108)];
    run(
        6,
        "Deploy staging",
        RunState::Passed,
        ago(now, 2 * 60),
        jobs,
    )
}
