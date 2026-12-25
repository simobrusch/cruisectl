//! The pipeline runs.

use jiff::Timestamp;

use super::{ACTIONS, MAIN, PAGE, REPO, SHOP, TRUNK, ago, pr_id};
use crate::domain::{Check, CheckState, Job, Need, Run, RunState, Sha, StepState, Workflow};

/// The checks that the rules of the repo name.
const REQUIRED: [&str; 2] = ["build", "unit tests"];
/// The newest commit of each branch.
const HEADS: [(&str, &str); 6] = [
    (
        "PAY-133-audit-log-endpoint",
        "5d1c0a7f3be94c21a6f0d8e47b9352cc10e4fa86",
    ),
    (
        "PAY-139-rename-export-columns",
        "9b27e4d05fa1836c7e92bd40c5183fe67a2d90b4",
    ),
    (
        "PAY-142-retry-webhooks",
        "c3f8a916e07b42d59184ce6fb02ad7935e61840f",
    ),
    (
        "PAY-148-fix-date-parsing",
        "71e6b2c94d8f05a3bc17e9d2604fa85c39b0d7e2",
    ),
    (
        "PAY-129-token-refresh",
        "e80d47b1c62f9a53d7048be1f59c36a204d8b71c",
    ),
    ("v2.14.0", "2a95cf7e108b4d36f1e7a05c9d82b64e730fc1a9"),
];
const MAIN_HEAD: &str = "4f06d3ab97e15c28b0d6f4e8a1c7359280be6d4f";
const SHOP_HEAD: &str = "b61f0e8d27c4953aa8e1d70f62b9c5340de7a81c";
/// So that a job of one run never has the ID of another one's.
const JOBS_OF_A_RUN: u64 = 100;

pub(super) fn head(branch: &str) -> Sha {
    let known = HEADS.iter().find(|(name, _)| *name == branch);
    Sha(known.map_or(MAIN_HEAD, |(_, head)| head).into())
}

/// The jobs as the checks of the commit.
pub(super) fn checks(run: &Run) -> Vec<Check> {
    let check = |job: &Job| Check {
        name: job.name.clone(),
        state: check_state(job.state),
        need: if REQUIRED.contains(&job.name.as_str()) {
            Need::Required
        } else {
            Need::Optional
        },
        job: Some(job.id),
        url: Some(format!("{}/job/{}", run.url, job.id)),
        ..as_check(run)
    };
    run.known_jobs().iter().map(check).collect()
}

/// The whole run, by the name of its workflow.
pub(super) fn as_check(run: &Run) -> Check {
    Check {
        name: run.workflow.clone(),
        workflow: Some(run.workflow.clone()),
        workflow_id: Some(super::workflows::id(&run.workflow)),
        event: Some(run.event.clone()),
        pr: run.pr.as_ref().map(|pr| pr.number),
        app: Some(ACTIONS),
        run: Some(run.id),
        attempt: Some(run.attempt),
        state: check_state(run.state),
        need: Need::Optional,
        job: None,
        url: Some(run.url.clone()),
        at: Some(run.at),
    }
}

fn check_state(state: RunState) -> CheckState {
    match state {
        RunState::Queued => CheckState::Waiting,
        RunState::Running => CheckState::Running,
        RunState::Passed => CheckState::Passed,
        RunState::Failed => CheckState::Failed,
        RunState::WaitingForApproval => CheckState::AwaitingApproval,
        RunState::Cancelled => CheckState::Cancelled,
        RunState::Skipped => CheckState::Skipped,
        RunState::TimedOut => CheckState::TimedOut,
        RunState::ActionRequired => CheckState::ActionRequired,
        RunState::StartupFailure => CheckState::StartupFailure,
        RunState::Neutral => CheckState::Neutral,
        RunState::Stale => CheckState::Stale,
        RunState::Other => CheckState::Other,
    }
}

pub(super) fn runs(now: Timestamp) -> Vec<Run> {
    vec![
        failed_ci(now),
        nightly(now),
        production(now),
        running_ci(now),
        passed_ci(now),
        staging(now),
        preview(now),
        shop_ci(now),
    ]
}

/// A run on the main branch.
fn run(id: u64, workflow: &str, state: RunState, at: Timestamp, jobs: Vec<Job>) -> Run {
    let numbered = |(number, job)| Job {
        id: id * JOBS_OF_A_RUN + number,
        ..job
    };
    Run {
        id,
        attempt: 1,
        repo: REPO.into(),
        workflow: workflow.into(),
        series: super::workflows::id(workflow).to_string(),
        branch: MAIN.into(),
        head: head(MAIN),
        event: "push".into(),
        url: format!("{PAGE}/actions/runs/{id}"),
        pr: None,
        state,
        jobs: Some((1..).zip(jobs).map(numbered).collect()),
        at,
    }
}

/// A run on the main branch of the other repo.
fn shop_run(id: u64, workflow: &str, state: RunState, at: Timestamp, jobs: Vec<Job>) -> Run {
    Run {
        repo: SHOP.into(),
        branch: TRUNK.into(),
        head: Sha(SHOP_HEAD.into()),
        url: format!("https://github.com/{SHOP}/actions/runs/{id}"),
        ..run(id, workflow, state, at, jobs)
    }
}

/// One that the user has started by hand.
pub(super) fn started(id: u64, repo: &str, workflow: &Workflow, branch: &str) -> Run {
    let head = if repo == SHOP {
        Sha(SHOP_HEAD.into())
    } else {
        head(branch)
    };
    Run {
        repo: repo.into(),
        series: workflow.id.to_string(),
        branch: branch.into(),
        head,
        event: "workflow_dispatch".into(),
        url: format!("https://github.com/{repo}/actions/runs/{id}"),
        ..run(
            id,
            &workflow.name,
            RunState::Queued,
            Timestamp::now(),
            Vec::new(),
        )
    }
}

/// The run of the CI workflow for a pull request.
fn ci(id: u64, number: u32, branch: &str, state: RunState, at: Timestamp, jobs: Vec<Job>) -> Run {
    Run {
        branch: branch.into(),
        head: head(branch),
        event: "pull_request".into(),
        pr: Some(pr_id(number)),
        ..run(id, "CI", state, at, jobs)
    }
}

fn job(name: &str, state: RunState, seconds: Option<u32>) -> Job {
    Job {
        id: 0,
        name: name.into(),
        state,
        seconds,
        steps: Vec::new(),
    }
}

/// A job that failed in its last step.
fn failed(name: &str, seconds: u32, steps: [&str; 2]) -> Job {
    let step = |(number, name): (u32, &str), state| StepState {
        number,
        name: name.into(),
        state,
    };
    let [first, last] = steps;
    Job {
        steps: vec![
            step((1, first), RunState::Passed),
            step((2, last), RunState::Failed),
        ],
        ..job(name, RunState::Failed, Some(seconds))
    }
}

fn passed(name: &str, seconds: u32) -> Job {
    job(name, RunState::Passed, Some(seconds))
}

fn failed_ci(now: Timestamp) -> Run {
    let jobs = vec![
        passed("build", 130),
        passed("lint", 31),
        failed("unit tests", 182, ["Check out", "Run tests"]),
        job("integration", RunState::Cancelled, None),
    ];
    let branch = "PAY-148-fix-date-parsing";
    ci(1, 90, branch, RunState::Failed, ago(now, 4), jobs)
}

fn nightly(now: Timestamp) -> Run {
    let jobs = vec![
        passed("set up", 45),
        failed("checkout flow", 520, ["Start the shop", "Run the browser"]),
    ];
    Run {
        event: "schedule".into(),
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
        head: head("v2.14.0"),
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

fn preview(now: Timestamp) -> Run {
    let jobs = vec![
        passed("build pages", 74),
        job("upload preview", RunState::Running, None),
    ];
    let state = RunState::Running;
    shop_run(7, "Deploy preview", state, ago(now, 2), jobs)
}

fn shop_ci(now: Timestamp) -> Run {
    let jobs = vec![
        passed("build", 96),
        passed("unit tests", 141),
        passed("lint", 22),
    ];
    shop_run(8, "CI", RunState::Passed, ago(now, 50), jobs)
}
