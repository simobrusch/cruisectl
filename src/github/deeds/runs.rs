//! Starts runs, also once more, and cancels them.

use std::cmp::Ordering;

use jiff::{SignedDuration, Timestamp};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::domain::{Deed, Made, RerunWhat};
use crate::github::error::Failed;
use crate::github::found::Found as Read;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::{check_ref, owner_and_name};
use crate::ports::{Found, Sent};

/// GitHub starts no older run again.
const LONGEST: SignedDuration = SignedDuration::from_hours(30 * 24);
/// How often it does that for one run.
const MOST_RERUNS: u32 = 50;
/// Of the starts since then. More of them can't be told apart anyway.
const MOST_FOUND: usize = 100;

const OTHER_ATTEMPT: &str = "The run was started again meanwhile. Look at it again.";

#[derive(Clone, Deserialize)]
struct Raw {
    id: u64,
    #[serde(default = "first")]
    run_attempt: u32,
    status: Option<String>,
    conclusion: Option<String>,
    head_branch: Option<String>,
    created_at: Timestamp,
    /// Who started it, also if somebody else did that again later.
    actor: Option<Actor>,
}

#[derive(Clone, Deserialize)]
struct Actor {
    id: u64,
}

#[derive(Clone, Deserialize)]
struct RawJob {
    run_id: u64,
    run_attempt: Option<u32>,
}

fn first() -> u32 {
    1
}

impl Raw {
    fn is_over(&self) -> bool {
        self.status.as_deref() == Some("completed")
    }
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    match deed {
        Deed::Start {
            repo,
            workflow,
            branch,
            inputs,
        } => start(hands, repo, *workflow, branch, inputs).await,
        Deed::Rerun {
            repo,
            run,
            attempt,
            what,
        } => rerun(hands, repo, *run, *attempt, *what).await,
        Deed::Cancel {
            repo,
            run,
            attempt,
            force,
        } => cancel(hands, repo, *run, *attempt, *force).await,
        _ => Err(not_ours()),
    }
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    match deed {
        Deed::Start {
            repo,
            workflow,
            branch,
            ..
        } => find_start(on, repo, *workflow, branch, sent.since).await,
        Deed::Rerun {
            repo, run, attempt, ..
        } => {
            let now = read(on, repo, *run).await?;
            Ok(if now.run_attempt > *attempt {
                Found::Made(Made::Done)
            } else if now.is_over() {
                Found::NotMade(None)
            } else {
                // It was over when this was sent, so something is about to start.
                Found::Unclear
            })
        }
        Deed::Cancel {
            repo, run, attempt, ..
        } => {
            let now = read(on, repo, *run).await?;
            Ok(if now.run_attempt != *attempt || !now.is_over() {
                Found::Unclear
            } else if now.conclusion.as_deref() == Some("cancelled") {
                Found::Made(Made::Done)
            } else {
                let why = "The run ended before it could be cancelled.";
                Found::NotMade(Some(why.into()))
            })
        }
        _ => Err(not_ours()),
    }
}

async fn start(
    hands: &Hands<'_>,
    repo: &str,
    workflow: u64,
    branch: &str,
    inputs: &[(String, String)],
) -> Result<Made, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    check_ref(branch)?;
    let id = workflow.to_string();
    let at = [
        "repos",
        owner,
        name,
        "actions",
        "workflows",
        &id,
        "dispatches",
    ];
    let inputs = inputs.iter().cloned();
    let inputs: Map<String, Value> = inputs.map(|(name, value)| (name, value.into())).collect();
    let body = json!({"ref": branch, "inputs": inputs});
    let answer = hands.send(Method::POST, &at, &body).await?;
    let run = answer
        .body
        .and_then(|body| body["workflow_run_id"].as_u64());
    Ok(Made::Started(run))
}

async fn rerun(
    hands: &Hands<'_>,
    repo: &str,
    run: u64,
    attempt: u32,
    what: RerunWhat,
) -> Result<Made, Failed> {
    let now = read_before(hands, repo, run, attempt).await?;
    let why = if !now.is_over() {
        "The run isn't over yet. Wait for its end, or cancel it first."
    } else if now.run_attempt > MOST_RERUNS {
        "GitHub starts a run again at most 50 times, and this one has had them all. \
         Start its workflow anew with :run."
    } else if Timestamp::now().duration_since(now.created_at) > LONGEST {
        "GitHub starts a run again only for 30 days, and this one is older. \
         Start its workflow anew with :run."
    } else {
        let id = run.to_string();
        return match what {
            RerunWhat::All => post(hands, repo, &["runs", &id, "rerun"]).await,
            RerunWhat::Failed => post(hands, repo, &["runs", &id, "rerun-failed-jobs"]).await,
            RerunWhat::Job(job) => {
                check_job(hands, repo, run, attempt, job).await?;
                post(hands, repo, &["jobs", &job.to_string(), "rerun"]).await
            }
        };
    };
    Err(Failed::NotSent(why.into()))
}

/// GitHub starts a job alone only if the last attempt had it. After the failed jobs
/// ran again, the others still belong to the attempt before.
async fn check_job(
    hands: &Hands<'_>,
    repo: &str,
    run: u64,
    attempt: u32,
    job: u64,
) -> Result<(), Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let at = ["repos", owner, name, "actions", "jobs", &job.to_string()];
    let read = hands.reader().get::<RawJob>(&at, &[]).await;
    let read = read.map_err(Failed::before_change)?.into_inner();
    let (Read::Whole(job) | Read::Part(job, _)) = &*read;
    let why = match job.run_attempt.map(|its| its.cmp(&attempt)) {
        _ if job.run_id != run => "This job isn't in this run. Look at the run again.",
        Some(Ordering::Less) => {
            "GitHub can't run this job alone, because the last attempt didn't include it. \
             Run all jobs again."
        }
        Some(Ordering::Greater) => OTHER_ATTEMPT,
        Some(Ordering::Equal) | None => return Ok(()),
    };
    Err(Failed::NotSent(why.into()))
}

async fn cancel(
    hands: &Hands<'_>,
    repo: &str,
    run: u64,
    attempt: u32,
    force: bool,
) -> Result<Made, Failed> {
    let now = read_before(hands, repo, run, attempt).await?;
    if now.is_over() {
        let why = "The run is over already, so there is nothing to cancel.";
        return Err(Failed::NotSent(why.into()));
    }
    let how = if force { "force-cancel" } else { "cancel" };
    post(hands, repo, &["runs", &run.to_string(), how]).await
}

async fn post(hands: &Hands<'_>, repo: &str, what: &[&str]) -> Result<Made, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let at = [&["repos", owner, name, "actions"], what].concat();
    hands.send(Method::POST, &at, &json!({})).await?;
    Ok(Made::Done)
}

/// The run right before it is changed. The user has decided about one attempt, and a
/// newer one is none of that.
async fn read_before(hands: &Hands<'_>, repo: &str, run: u64, attempt: u32) -> Result<Raw, Failed> {
    let now = read(&hands.reader(), repo, run).await;
    let now = now.map_err(Failed::before_change)?;
    if now.run_attempt == attempt {
        Ok(now)
    } else {
        Err(Failed::NotSent(OTHER_ATTEMPT.into()))
    }
}

async fn read(on: &Reader, repo: &str, run: u64) -> Result<Raw, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let id = run.to_string();
    let at = ["repos", owner, name, "actions", "runs", &id];
    let query = [("exclude_pull_requests", "true")];
    let read = on.get::<Raw>(&at, &query).await?.into_inner();
    let (Read::Whole(run) | Read::Part(run, _)) = &*read;
    Ok(run.clone())
}

/// Only a single run that fits is surely the one. GitHub can be slow to list a new
/// run, so none doesn't mean that nothing was started.
async fn find_start(
    on: &Reader,
    repo: &str,
    workflow: u64,
    branch: &str,
    since: Option<Timestamp>,
) -> Result<Found, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    // GitHub names whole seconds only.
    let since = since.and_then(|since| Timestamp::from_second(since.as_second()).ok());
    let Some(since) = since else {
        return Ok(Found::Unclear);
    };
    let id = workflow.to_string();
    let at = ["repos", owner, name, "actions", "workflows", &id, "runs"];
    let created = format!(">={since}");
    let query = [
        ("event", "workflow_dispatch"),
        ("created", created.as_str()),
        ("exclude_pull_requests", "true"),
    ];
    let read = on.pages::<Raw>(&at, &query, MOST_FOUND).await?;
    let Read::Whole(runs) = read else {
        return Ok(Found::Unclear);
    };
    let is_mine = |run: &&Raw| {
        let by_me = run
            .actor
            .as_ref()
            .is_some_and(|by| by.id.to_string() == on.me().id);
        by_me && run.created_at >= since && run.head_branch.as_deref() == Some(short(branch))
    };
    let mut mine = runs.iter().filter(is_mine);
    Ok(match (mine.next(), mine.next()) {
        (Some(run), None) => Found::Made(Made::Started(Some(run.id))),
        _ => Found::Unclear,
    })
}

/// The name of a branch or a tag as a run shows it.
fn short(name: &str) -> &str {
    let short = name.strip_prefix("refs/heads/");
    let short = short.or_else(|| name.strip_prefix("refs/tags/"));
    short.unwrap_or(name)
}

fn not_ours() -> Failed {
    Failed::NotSent("This has nothing to do with runs.".into())
}

#[cfg(test)]
mod tests;
