//! A pull request right before it is changed.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use tokio::time::Instant;

use crate::domain::{PrId, Sha};
use crate::github::error::{Failed, unreadable};
use crate::github::found::{Found as Read, Missing};
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;

/// For so long, what was read right before a change counts as true.
pub(super) const FRESH: Duration = Duration::from_secs(3);

/// Without the reviews of others: GitHub shows an unsent one only to its author.
const PR_NOW: &str = "query PrNow($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id state isDraft headRefOid viewerDidAuthor
      reviews(first: 1, states: PENDING) { totalCount }
    }
  }
}";

#[derive(Deserialize)]
pub(super) struct Answer<R> {
    pub repository: R,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WithPr<T> {
    pub pull_request: Option<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Count {
    pub total_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Now {
    pub id: String,
    pub state: String,
    pub is_draft: bool,
    pub head_ref_oid: String,
    pub viewer_did_author: bool,
    pub reviews: Count,
}

pub(super) async fn read(on: &Reader, pr: &PrId) -> Result<Option<Now>, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let answer = on.ask::<Answer<WithPr<Now>>>(PR_NOW, variables).await?;
    whole(answer, |answer| answer.repository.pull_request.is_none())
        .map(|answer| answer.repository.pull_request)
}

/// The answer, unless it lacks something: what GitHub refuses to give is `null`, and
/// must not be taken for something that isn't there. Only a pull request may lack that
/// way, which GitHub also calls an error.
pub(super) fn whole<T>(read: Read<T>, is_gone: impl Fn(&T) -> bool) -> Result<T, Failed> {
    match read.split() {
        (answer, None) => Ok(answer),
        (answer, Some(_)) if is_gone(&answer) => Ok(answer),
        (_, Some(Missing::Denied(denied))) => {
            let first = denied.into_iter().next().map(|denied| denied.why);
            Err(first.unwrap_or_else(unreadable))
        }
        (_, Some(Missing::Items)) => Err(unreadable()),
    }
}

/// The pull request, if it is still open and at the commit that the user saw.
pub(super) async fn read_before(hands: &Hands<'_>, pr: &PrId, head: &Sha) -> Result<Now, Failed> {
    let now = read(&hands.reader(), pr).await;
    let now = now.map_err(Failed::before_change)?;
    let now = now.ok_or_else(|| gone(pr))?;
    check(pr, &now.state, &now.head_ref_oid, head)?;
    Ok(now)
}

pub(super) fn check(pr: &PrId, state: &str, now: &str, head: &Sha) -> Result<(), Failed> {
    check_open(pr, state)?;
    if now == head.0 {
        Ok(())
    } else {
        Err(moved(pr))
    }
}

pub(super) fn check_open(pr: &PrId, state: &str) -> Result<(), Failed> {
    let why = match state {
        "OPEN" => return Ok(()),
        "MERGED" => format!("{pr} is already merged."),
        _ => format!("{pr} is already closed."),
    };
    Err(Failed::NotSent(why))
}

/// Until when a change may go out that relies on something read just now. It can have to
/// wait for others before it.
pub(super) fn latest() -> Instant {
    Instant::now() + FRESH
}

pub(super) fn moved(pr: &PrId) -> Failed {
    Failed::NotSent(format!(
        "{pr} has other commits now than those you saw. Look at it again."
    ))
}

pub(super) fn gone(pr: &PrId) -> Failed {
    Failed::NotSent(format!(
        "{pr} isn't on GitHub any more, or your login may not see it."
    ))
}

/// GitHub gave an answer to a change that says nothing.
pub(super) fn unclear() -> Failed {
    Failed::NoAnswer("GitHub didn't say what became of this.".into())
}
