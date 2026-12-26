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

const EMPTY: &str = "There is no new text for the description. Start this again.";
const CHANGED: &str = "Somebody changed cruisectl's part of the description, so cruisectl \
    leaves it as it is. To get updates again, put the old text back: \"edited\" above it on GitHub \
    shows it.";
const UNKNOWN: &str = "The description already has an older part of cruisectl. To get a new one, \
    edit the description on GitHub and delete the old one with the two hidden lines around it.";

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
    /// The versions of the description, with the first one as soon as there is a second.
    /// GitHub may leave out the list.
    user_content_edits: Option<Part<Edit>>,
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
    user_content_edits: Option<Count>,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let (pr, part, was) = parts(deed)?;
    // The log forgets what was written, and nobody could find an empty one again.
    if part.trim().is_empty() {
        return Err(Failed::Refused(EMPTY.into()));
    }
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
    // Our change is one more, and the first one ever makes two. If GitHub doesn't say how
    // many there were, any that is too many can be from somebody else.
    let expected = (now.versions().unwrap_or(0) + 1).max(2);
    let is_alone = changed.user_content_edits;
    let is_alone = is_alone.is_some_and(|versions| versions.total_count <= expected);
    Ok(if is_alone { Made::Done } else { Made::DoneOver })
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    let (pr, part, was) = parts(deed)?;
    // It would say nothing about the text.
    let now = read(on, pr).await?.ok_or_else(|| gone(pr))?;
    let has_two = now.has_two_since(sent.since);
    if !part.trim().is_empty() && has(&now.body, part) {
        return Ok(Found::Made(if has_two == Some(true) {
            Made::DoneOver
        } else {
            Made::Done
        }));
    }
    // If ours arrived and somebody undid it, that made two versions. Then nobody may say
    // that it wasn't made, or our part would come back.
    let can_be_undone = match own_part(&now.body) {
        Ok(known) if part_hash(known) == *was => has_two.unwrap_or(false),
        Err(PartMissing::Gone) if was.0.is_none() => {
            has_two.unwrap_or_else(|| now.versions().is_none_or(|count| count > 2))
        }
        _ => true,
    };
    Ok(if can_be_undone {
        Found::Unclear
    } else {
        Found::NotMade(None)
    })
}

impl Now {
    /// `None` if GitHub doesn't say it.
    fn versions(&self) -> Option<usize> {
        Some(self.user_content_edits.as_ref()?.total_count)
    }

    /// Whether the description can have changed more than once since then: by us, and by
    /// somebody else. `None` without the time.
    fn has_two_since(&self, since: Option<Timestamp>) -> Option<bool> {
        // GitHub names no parts of a second.
        let since = since.and_then(|since| Timestamp::from_second(since.as_second()).ok())?;
        let edits = self.user_content_edits.as_ref();
        let Some(edits) = edits.filter(|edits| edits.is_whole()) else {
            return Some(true);
        };
        let edits = edits.nodes.iter().flatten();
        Some(edits.filter(|edit| edit.edited_at >= since).count() > 1)
    }
}

/// The description with this part in the place of the one that the user saw.
fn with_part(body: &str, part: &str, was: &PartHash) -> Result<String, Failed> {
    let changed = match (own_part(body), &was.0) {
        (Err(PartMissing::Gone), None) => add_part(body, part),
        (Err(why), _) => Err(why),
        (Ok(_), None) => return Err(Failed::Theirs(UNKNOWN.into())),
        (Ok(known), Some(_)) if part_hash(known) != *was => {
            return Err(Failed::Theirs(CHANGED.into()));
        }
        (Ok(_), Some(_)) => replace_part(body, part),
    };
    changed.map_err(|why| match why {
        PartMissing::TooLong => Failed::Refused(why.to_string()),
        why => Failed::Theirs(why.to_string()),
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
