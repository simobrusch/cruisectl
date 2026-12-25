//! Answers for the environments that a run waits for.

use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use tokio::time::Instant;

use crate::domain::{Deed, Deployment, Made};
use crate::github::deployments::{Now, what_waits};
use crate::github::error::Failed;
use crate::github::found::Found as Read;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::ports::{Found, Sent};

const OTHER_ATTEMPT: &str = "The run was started again meanwhile. Look at it again.";
const OTHER_COMMIT: &str = "The run is about another commit now. Look at it again.";

/// What somebody has said about some environments. GitHub doesn't tell when, nor in
/// which attempt.
#[derive(Clone, Deserialize)]
struct RawAnswer {
    state: String,
    comment: Option<String>,
    /// `None` if the account is gone.
    user: Option<RawId>,
    environments: Vec<RawId>,
}

#[derive(Clone, Deserialize)]
struct RawId {
    id: u64,
}

impl RawAnswer {
    fn is_about(&self, environment: u64) -> bool {
        self.environments.iter().any(|its| its.id == environment)
    }

    fn is_by(&self, me: &str) -> bool {
        let by = self.user.as_ref();
        by.is_some_and(|by| by.id.to_string() == me)
    }
}

fn state(approve: bool) -> &'static str {
    if approve { "approved" } else { "rejected" }
}

/// For so long, what was read about the run counts as true.
const FRESH: Duration = Duration::from_secs(3);

/// GitHub itself compares neither the attempt nor the commit, so both are read right
/// before. A gap remains: if somebody ends the run, starts it again and it waits for the
/// same environment, all within [`FRESH`] and the way to GitHub and back, the new attempt gets the
/// answer. It has the same commit, since a run never changes that.
pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let Deed::Deploy {
        repo,
        run,
        environments,
        approve,
        comment,
        ..
    } = deed
    else {
        return Err(not_ours());
    };
    let read = what_waits(&hands.reader(), repo, *run).await;
    let (waiting, now) = read.map_err(Failed::before_change)?;
    let latest = Instant::now() + FRESH;
    let is_mine = now.is_by(&hands.reader().me().id);
    if let Some(why) = objection(deed, &now, &waiting, is_mine) {
        return Err(Failed::NotSent(why));
    }
    let (owner, name) = owner_and_name(repo)?;
    let id = run.to_string();
    let at = [
        "repos",
        owner,
        name,
        "actions",
        "runs",
        &id,
        "pending_deployments",
    ];
    let ids: Vec<u64> = environments.iter().map(|(id, _)| *id).collect();
    let body = json!({"environment_ids": ids, "state": state(*approve), "comment": comment});
    hands.send_until(latest, Method::POST, &at, &body).await?;
    Ok(Made::Done)
}

/// Why the user can't mean what the run waits for now.
fn objection(deed: &Deed, now: &Now, waiting: &[Deployment], is_mine: bool) -> Option<String> {
    let Deed::Deploy {
        attempt,
        head,
        environments,
        ..
    } = deed
    else {
        return None;
    };
    if now.attempt() != *attempt {
        return Some(OTHER_ATTEMPT.into());
    }
    if now.head() != *head {
        return Some(OTHER_COMMIT.into());
    }
    if now.is_over() {
        return Some("The run is over already.".into());
    }
    if environments.is_empty() {
        return Some("Choose an environment first.".into());
    }
    environments.iter().find_map(|(id, name)| {
        let Some(its) = waiting.iter().find(|its| its.environment == *id) else {
            return Some(format!(
                "Nothing was sent, because \"{name}\" doesn't wait for an answer any more."
            ));
        };
        if its.name != *name {
            let now = &its.name;
            return Some(format!(
                "\"{name}\" is called \"{now}\" now. Look at it again."
            ));
        }
        its.refusal(is_mine)
    })
}

/// Looks for the answer, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, _: &Sent) -> Result<Found, Failed> {
    let Deed::Deploy {
        repo,
        run,
        attempt,
        environments,
        ..
    } = deed
    else {
        return Err(not_ours());
    };
    let (owner, name) = owner_and_name(repo)?;
    let id = run.to_string();
    let at = ["repos", owner, name, "actions", "runs", &id, "approvals"];
    let answers = on.get::<Vec<RawAnswer>>(&at, &[]).await?.into_inner();
    let Read::Whole(answers) = &*answers else {
        return Ok(Found::Unclear);
    };
    // Last, so that it shows an answer that arrived meanwhile.
    let (waiting, now) = what_waits(on, repo, *run).await?;
    if now.attempt() != *attempt {
        return Ok(Found::Unclear);
    }
    let me = &on.me().id;
    let mine = |id| {
        answers
            .iter()
            .any(|its| its.is_about(id) && is_it(its, deed, me))
    };
    let ids = || environments.iter().map(|(id, _)| *id);
    let waits = |id| waiting.iter().find(|its| its.environment == id);
    if !ids().any(mine) {
        // If it doesn't wait any more, most likely this very answer let it go on. With a
        // timer, it can still wait after an answer.
        let is_untouched = ids().all(|id| waits(id).is_some_and(|its| its.wait_minutes == 0));
        return Ok(if is_untouched {
            Found::NotMade(None)
        } else {
            Found::Unclear
        });
    }
    if *attempt > 1 {
        // It can be the answer for an attempt before.
        return Ok(Found::Unclear);
    }
    // It can also be one for a job before. Then the run still waits, or something else
    // let it go on.
    let is_surely_it = ids().all(|id| {
        let mut its = answers.iter().filter(|its| its.is_about(id));
        let is_only_mine = its.all(|its| is_it(its, deed, me) && has_comment(its, deed));
        mine(id) && is_only_mine && waits(id).is_none()
    });
    Ok(if is_surely_it && !now.was_cancelled() {
        Found::Made(Made::Done)
    } else {
        Found::Unclear
    })
}

/// Whether the user has said this, whatever the comment is.
fn is_it(answer: &RawAnswer, deed: &Deed, me: &str) -> bool {
    matches!(deed, Deed::Deploy { approve, .. } if answer.state == state(*approve))
        && answer.is_by(me)
}

/// The engine doesn't keep the comment for long, so a deed without one says nothing.
fn has_comment(answer: &RawAnswer, deed: &Deed) -> bool {
    let Deed::Deploy { comment, .. } = deed else {
        return false;
    };
    let its = answer.comment.as_deref().unwrap_or_default();
    comment.trim().is_empty() || its.trim() == comment.trim()
}

fn not_ours() -> Failed {
    Failed::NotSent("This has nothing to do with deployments.".into())
}

#[cfg(test)]
mod tests;
