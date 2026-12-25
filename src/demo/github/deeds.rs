//! What the user does on the GitHub of the demo. It all happens at once, and nothing
//! of it leaves this computer.

use jiff::Timestamp;

use super::{Site, deployments, prs, pulls, runs, talk, workflows};
use crate::domain::{
    Deed, Input, Job, Made, PrId, Remark, RemarkId, RerunWhat, Run, RunState, Talk, Thread,
    ThreadId, ThreadKind,
};
use crate::ports::{GitHubData, PortError};

/// `now` is the time of the demo.
pub(in crate::demo) fn make(
    deed: &Deed,
    site: &mut Site,
    now: Timestamp,
) -> Result<Made, PortError> {
    match deed {
        Deed::Cancel {
            repo, run, attempt, ..
        } => {
            let run = known(&mut site.data, repo, *run, *attempt)?;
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
            note(&run, site);
            Ok(Made::Done)
        }
        Deed::Rerun {
            repo,
            run,
            attempt,
            what,
        } => {
            let run = known(&mut site.data, repo, *run, *attempt)?;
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
            note(&run, site);
            Ok(Made::Done)
        }
        Deed::Start {
            repo,
            workflow,
            branch,
            inputs,
        } => start(&mut site.data, repo, *workflow, branch, inputs),
        Deed::Deploy {
            repo,
            run,
            attempt,
            head,
            environments,
            approve,
            ..
        } => {
            let run = known(&mut site.data, repo, *run, *attempt)?;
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
            note(&run, site);
            Ok(Made::Done)
        }
        deed => answer(deed, site, now),
    }
}

/// What changes the talk about a pull request.
fn answer(deed: &Deed, site: &mut Site, now: Timestamp) -> Result<Made, PortError> {
    match deed {
        Deed::Comment { pr, body } => {
            let remark = said(site, body, now)?;
            let id = remark.id.clone();
            change(site, pr, |talk| {
                talk.threads.push(Thread {
                    id: ThreadId(remark.id.0.clone()),
                    ..talk::below(remark, ThreadKind::Conversation)
                });
                Ok(Made::Commented(id))
            })
        }
        Deed::Reply { pr, thread, body } => {
            let remark = said(site, body, now)?;
            let id = remark.id.clone();
            change(site, pr, |talk| {
                known_thread(talk, thread)?.remarks.push(remark);
                Ok(Made::Commented(id))
            })
        }
        Deed::Resolve {
            pr,
            thread,
            resolved,
            seen,
        } => change(site, pr, |talk| {
            let thread = known_thread(talk, thread)?;
            let last = thread.remarks.last();
            if *resolved && last.is_some_and(|last| !seen.contains(&last.as_seen())) {
                return Err(refused(
                    "Somebody has written here since. Look at it again.",
                ));
            }
            if thread.is_resolved == *resolved {
                return Err(refused("This conversation is like that already."));
            }
            *thread = talk::resolved(thread.clone(), *resolved);
            Ok(Made::Done)
        }),
        deed => pulls::make(deed, site, now),
    }
}

/// Something new that the user says.
fn said(site: &Site, body: &str, now: Timestamp) -> Result<Remark, PortError> {
    let me = site.data.me.clone();
    let me = me.ok_or_else(|| refused("Nobody is logged in."))?;
    let known = site.talks.values().flat_map(|talk| &talk.threads);
    let count: usize = known.map(|thread| thread.remarks.len()).sum();
    // The demo can lie in the past, but nobody answers before the question.
    let at = now.max(Timestamp::now());
    Ok(Remark {
        id: RemarkId(format!("PRRC_new_{count}")),
        ..talk::remark(me, at, body)
    })
}

/// The pull request shows at once what was said about it.
fn change(
    site: &mut Site,
    id: &PrId,
    change: impl FnOnce(&mut Talk) -> Result<Made, PortError>,
) -> Result<Made, PortError> {
    let mut prs = site.data.prs.iter_mut();
    let pr = prs.find(|pr| pr.id == *id);
    let pr = pr.ok_or_else(|| refused("The demo doesn't have this pull request."))?;
    let made = change(site.talks.entry(id.number).or_insert_with(talk::none))?;
    let mut runs = site.data.runs.iter();
    let run = runs.find(|run| run.pr.as_ref() == Some(id));
    *pr = prs::judged(pr.clone(), run, &site.talks);
    Ok(made)
}

fn known_thread<'a>(talk: &'a mut Talk, id: &ThreadId) -> Result<&'a mut Thread, PortError> {
    let mut threads = talk.threads.iter_mut();
    let known = threads.find(|thread| thread.id == *id && thread.kind == ThreadKind::Lines);
    known.ok_or_else(|| refused("The demo doesn't have this conversation."))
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
fn note(run: &Run, site: &mut Site) {
    let its = site.data.prs.iter_mut();
    for pr in its.filter(|pr| run.pr.as_ref() == Some(&pr.id)) {
        *pr = prs::judged(pr.clone(), Some(run), &site.talks);
    }
}

pub(super) fn refused(why: &str) -> PortError {
    PortError::Refused(why.into())
}
