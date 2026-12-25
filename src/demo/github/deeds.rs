//! What the user does on the GitHub of the demo. It all happens at once, and nothing
//! of it leaves this computer.

use jiff::Timestamp;

use super::{deployments, prs, pulls, runs, workflows};
use crate::domain::{Deed, Input, Job, Made, RerunWhat, Run, RunState};
use crate::ports::{GitHubData, PortError};

/// `now` is the time of the demo.
pub(in crate::demo) fn make(
    deed: &Deed,
    data: &mut GitHubData,
    now: Timestamp,
) -> Result<Made, PortError> {
    match deed {
        Deed::Cancel {
            repo, run, attempt, ..
        } => {
            let run = known(data, repo, *run, *attempt)?;
            if !run.state.may_go_on() {
                return Err(refused("This run is over already."));
            }
            run.state = RunState::Cancelled;
            for job in run.jobs.iter_mut().flatten() {
                if job.state.may_go_on() {
                    job.state = RunState::Cancelled;
                }
            }
            let run = run.clone();
            note(&run, data, now);
            Ok(Made::Done)
        }
        Deed::Rerun {
            repo,
            run,
            attempt,
            what,
        } => {
            let run = known(data, repo, *run, *attempt)?;
            if run.state.may_go_on() {
                return Err(refused("This run isn't over yet."));
            }
            let starts = |job: &Job| match what {
                RerunWhat::All => true,
                RerunWhat::Failed => job.state != RunState::Passed,
                RerunWhat::Job(id) => job.id == *id,
            };
            if !run.known_jobs().iter().any(starts) {
                return Err(refused("This run has no such job."));
            }
            for job in run.jobs.iter_mut().flatten().filter(|job| starts(job)) {
                *job = Job {
                    state: RunState::Queued,
                    seconds: None,
                    steps: Vec::new(),
                    ..job.clone()
                };
            }
            run.attempt += 1;
            run.state = RunState::Queued;
            run.at = Timestamp::now();
            let run = run.clone();
            note(&run, data, now);
            Ok(Made::Done)
        }
        Deed::Start {
            repo,
            workflow,
            branch,
            inputs,
        } => start(data, repo, *workflow, branch, inputs),
        Deed::Deploy {
            repo,
            run,
            attempt,
            head,
            environments,
            approve,
            ..
        } => {
            let run = known(data, repo, *run, *attempt)?;
            let known = deployments::of(run);
            let waiting = known.waiting.into_iter();
            let waiting: Vec<_> = waiting.map(|its| (its.environment, its.name)).collect();
            let is_known = known.head == *head && !waiting.is_empty() && waiting == *environments;
            if !is_known {
                return Err(refused("This run doesn't wait for that."));
            }
            let state = if *approve {
                RunState::Running
            } else {
                RunState::Failed
            };
            run.state = state;
            for job in run.jobs.iter_mut().flatten() {
                if job.state == RunState::WaitingForApproval {
                    job.state = state;
                }
            }
            let run = run.clone();
            note(&run, data, now);
            Ok(Made::Done)
        }
        deed => pulls::make(deed, data, now),
    }
}

fn start(
    data: &mut GitHubData,
    repo: &str,
    workflow: u64,
    branch: &str,
    given: &[(String, String)],
) -> Result<Made, PortError> {
    let all = workflows::all(repo).into_iter();
    let mut all = all.flat_map(|found| found.workflows);
    let found = all.find(|known| known.id == workflow);
    let asks = workflows::inputs(repo, workflow).and_then(|found| found.inputs);
    let (Some(found), Some(asks)) = (found, asks) else {
        return Err(refused("This workflow can't be started by hand."));
    };
    let is_missing = |ask: &&Input| {
        let mut given = given.iter();
        let has_value = given.any(|(name, value)| *name == ask.name && !value.is_empty());
        ask.required && !has_value
    };
    if let Some(ask) = asks.iter().find(is_missing) {
        return Err(refused(&format!("The input {} is missing.", ask.name)));
    }
    let id = data.runs.iter().map(|run| run.id).max().unwrap_or(0) + 1;
    data.runs.insert(0, runs::started(id, repo, &found, branch));
    Ok(Made::Started(Some(id)))
}

fn known<'a>(
    data: &'a mut GitHubData,
    repo: &str,
    id: u64,
    attempt: u32,
) -> Result<&'a mut Run, PortError> {
    let mut runs = data.runs.iter_mut();
    runs.find(|run| run.repo == repo && run.id == id && run.attempt == attempt)
        .ok_or_else(|| refused("The demo doesn't have this run."))
}

/// The pull request of the run shows its checks too.
fn note(run: &Run, data: &mut GitHubData, now: Timestamp) {
    let its = data.prs.iter_mut();
    for pr in its.filter(|pr| run.pr.as_ref() == Some(&pr.id)) {
        *pr = prs::judged(pr.clone(), Some(run), now);
    }
}

pub(super) fn refused(why: &str) -> PortError {
    PortError::Refused(why.into())
}
