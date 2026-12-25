//! What a run waits for before it goes on.

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::error::Failed;
use super::found::Found;
use super::log_text::tidy;
use super::reader::Reader;
use super::workflows::owner_and_name;
use crate::domain::{Deployment, Deployments, Sha};

/// GitHub counts them as reviewers, so the user has to know that there is somebody.
const NAMELESS: &str = "somebody without a name";

#[derive(Clone, Deserialize)]
struct RawWaiting {
    environment: RawEnvironment,
    /// In minutes.
    wait_timer: u32,
    current_user_can_approve: Option<bool>,
    reviewers: Vec<RawReviewer>,
}

#[derive(Clone, Deserialize)]
struct RawEnvironment {
    id: u64,
    name: String,
}

#[derive(Clone, Deserialize)]
struct RawReviewer {
    /// `None` if the login may not see it.
    reviewer: Option<RawName>,
}

/// A person has a login, and a team only a name.
#[derive(Clone, Deserialize)]
struct RawName {
    login: Option<String>,
    name: Option<String>,
}

#[derive(Clone, Deserialize)]
struct RawRun {
    /// Without a number, nobody could tell an old question from a new one.
    run_attempt: u32,
    head_sha: String,
    status: Option<String>,
    conclusion: Option<String>,
    head_commit: Option<RawCommit>,
    /// Who started this attempt. Whoever started the first one is somewhere else.
    triggering_actor: Option<RawPerson>,
}

#[derive(Clone, Deserialize)]
struct RawCommit {
    message: String,
}

#[derive(Clone, Deserialize)]
struct RawPerson {
    id: u64,
    login: String,
}

/// The run as it is now.
pub(super) struct Now(RawRun);

impl Now {
    pub fn attempt(&self) -> u32 {
        self.0.run_attempt
    }

    pub fn head(&self) -> Sha {
        Sha(self.0.head_sha.clone())
    }

    pub fn is_over(&self) -> bool {
        self.0.status.as_deref() == Some("completed")
    }

    pub fn was_cancelled(&self) -> bool {
        self.0.conclusion.as_deref() == Some("cancelled")
    }

    pub fn is_by(&self, me: &str) -> bool {
        let by = self.0.triggering_actor.as_ref();
        by.is_some_and(|by| by.id.to_string() == me)
    }
}

impl From<RawWaiting> for Deployment {
    fn from(raw: RawWaiting) -> Self {
        let name = |raw: RawReviewer| {
            let raw = raw.reviewer;
            let (login, name) = raw.map_or((None, None), |raw| (raw.login, raw.name));
            let team = || name.map(|name| format!("the team {}", tidy(&name)));
            let known = login.map(|login| tidy(&login)).or_else(team);
            known.unwrap_or_else(|| NAMELESS.into())
        };
        Self {
            environment: raw.environment.id,
            name: tidy(&raw.environment.name),
            may_approve: raw.current_user_can_approve,
            reviewers: raw.reviewers.into_iter().map(name).collect(),
            wait_minutes: raw.wait_timer,
        }
    }
}

pub(super) async fn read(on: &Reader, repo: &str, run: u64) -> Result<Deployments, Failed> {
    let (waiting, now) = what_waits(on, repo, run).await?;
    let title = now.0.head_commit.as_ref();
    let title = title.and_then(|commit| commit.message.lines().next());
    let by = now.0.triggering_actor.as_ref();
    Ok(Deployments {
        attempt: now.attempt(),
        head: now.head(),
        title: title.map(tidy).unwrap_or_default(),
        started_by: by.map(|by| tidy(&by.login)),
        is_mine: now.is_by(&on.me().id),
        waiting,
    })
}

/// The run is read last. If another attempt starts in between, the list is the older
/// one, and never that of an attempt that nobody has seen.
pub(super) async fn what_waits(
    on: &Reader,
    repo: &str,
    run: u64,
) -> Result<(Vec<Deployment>, Now), Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let id = run.to_string();
    let run = ["repos", owner, name, "actions", "runs", &id];
    let pending = [&run[..], &["pending_deployments"]].concat();
    let waiting: Vec<RawWaiting> = whole(on, &pending, &[]).await?;
    let now = whole(on, &run, &[("exclude_pull_requests", "true")]).await?;
    let waiting = waiting.into_iter().map(Deployment::from).collect();
    Ok((waiting, Now(now)))
}

/// What is missing could be just what the user decides about.
async fn whole<T: Clone + DeserializeOwned + Send + Sync + 'static>(
    on: &Reader,
    at: &[&str],
    query: &[(&str, &str)],
) -> Result<T, Failed> {
    match &*on.get::<T>(at, query).await?.into_inner() {
        Found::Whole(value) => Ok(value.clone()),
        Found::Part(..) => {
            let why = "GitHub didn't send all that this run waits for. Look at it on GitHub.";
            Err(Failed::Unreadable(why.into()))
        }
    }
}

#[cfg(test)]
mod tests;
