//! Changes our own part of a description, and nothing else in it.
//!
//! GitHub only takes a whole description, and has no way to say "only if it's still the
//! one that I read". So it is read right before, and the number of its versions tells
//! afterwards whether somebody else was faster.

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::now::{Answer, Count, WithPr, check_open, gone, latest, unclear, whole};
use crate::domain::pr_text::{PartMissing, add_part, own_part, part_hash, replace_part};
use crate::domain::{Deed, Made, PartHash, PrId};
use crate::github::error::Failed;
use crate::github::prs::Part;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::ports::{Found, Sent};

const CHANGED: &str = "Somebody changed cruisectl's part of the description, so cruisectl \
    leaves it as it is.";
const UNKNOWN: &str = "The description already has a part of cruisectl, which nobody has looked \
    at here. So cruisectl leaves it as it is.";

const DESCRIPTION: &str = "query Description($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id state body viewerCanUpdate
      userContentEdits(first: 100) { totalCount nodes { editedAt } }
    }
  }
}";
const DESCRIBE: &str = "mutation Describe($pr: ID!, $body: String!) {
  updatePullRequest(input: {pullRequestId: $pr, body: $body}) {
    pullRequest { body userContentEdits(first: 1) { totalCount } }
  }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Now {
    id: String,
    state: String,
    body: String,
    viewer_can_update: bool,
    /// The versions of the description, the first one too. None if there is only one.
    user_content_edits: Part<Edit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    edited_at: Timestamp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    body: String,
    user_content_edits: Count,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let (pr, part, was) = parts(deed)?;
    let now = read(&hands.reader(), pr).await;
    let now = now.map_err(Failed::before_change)?;
    let now = now.ok_or_else(|| gone(pr))?;
    let latest = latest();
    if has(&now.body, part) {
        return Ok(Made::Done);
    }
    check_open(pr, &now.state)?;
    if !now.viewer_can_update {
        let needs = format!("changing the description of {pr}");
        return Err(Failed::MissingRight { needs });
    }
    let body = with_part(&now.body, part, was)?;
    let variables = json!({"pr": now.id, "body": body});
    let changed = hands.change_until(latest, DESCRIBE, variables).await?;
    let (mut data, _) = changed.split();
    let changed = data["updatePullRequest"]["pullRequest"].take();
    let changed: Changed = serde_json::from_value(changed).map_err(|_| unclear())?;
    if !has(&changed.body, part) {
        return Err(unclear());
    }
    // The first change makes two versions, since GitHub also keeps the text from before.
    let expected = (now.user_content_edits.total_count + 1).max(2);
    Ok(if changed.user_content_edits.total_count > expected {
        Made::DoneOver
    } else {
        Made::Done
    })
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    let (pr, part, was) = parts(deed)?;
    let Some(now) = read(on, pr).await? else {
        return Ok(Found::Unclear);
    };
    let known = own_part(&now.body);
    Ok(match known {
        // The log forgets what was written.
        _ if !part.trim().is_empty() && has(&now.body, part) => {
            Found::Made(if now.has_more_edits(sent.since) {
                Made::DoneOver
            } else {
                Made::Done
            })
        }
        Ok(known) if part_hash(known) == *was => Found::NotMade(None),
        Err(PartMissing::Gone) if was.0.is_none() => Found::NotMade(None),
        _ => Found::Unclear,
    })
}

impl Now {
    /// Whether somebody else can have changed it around the time of our own change.
    fn has_more_edits(&self, since: Option<Timestamp>) -> bool {
        // GitHub names no parts of a second.
        let since = since.and_then(|since| Timestamp::from_second(since.as_second()).ok());
        let edits = self.user_content_edits.nodes.iter().flatten();
        since.is_some_and(|since| edits.filter(|edit| edit.edited_at >= since).count() > 1)
    }
}

/// The description with this part in the place of the one that the user saw.
fn with_part(body: &str, part: &str, was: &PartHash) -> Result<String, Failed> {
    let changed = match (own_part(body), &was.0) {
        (Err(PartMissing::Gone), None) => add_part(body, part),
        (Err(why), _) => Err(why),
        (Ok(_), None) => return Err(Failed::Conflict(UNKNOWN.into())),
        (Ok(known), Some(_)) if part_hash(known) != *was => {
            return Err(Failed::Conflict(CHANGED.into()));
        }
        (Ok(_), Some(_)) => replace_part(body, part),
    };
    changed.map_err(|why| match why {
        PartMissing::TooLong => Failed::Refused(why.to_string()),
        why => Failed::Conflict(why.to_string()),
    })
}

fn has(body: &str, part: &str) -> bool {
    own_part(body).is_ok_and(|known| part_hash(known) == part_hash(part))
}

async fn read(on: &Reader, pr: &PrId) -> Result<Option<Now>, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let read = on
        .ask::<Answer<WithPr<Now>>>(DESCRIPTION, variables)
        .await?;
    let read = whole(read, |answer| answer.repository.pull_request.is_none())?;
    Ok(read.repository.pull_request)
}

fn parts(deed: &Deed) -> Result<(&PrId, &str, &PartHash), Failed> {
    match deed {
        Deed::Describe { pr, part, was } => Ok((pr, part, was)),
        _ => Err(Failed::NotSent("This changes no description.".into())),
    }
}

#[cfg(test)]
mod tests;
