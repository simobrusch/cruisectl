//! Changes the title of a pull request, as long as it is still the one that we know.
//!
//! GitHub has no way to say "only if it's still the one that I read". So it is read right
//! before, and the list of its changes tells afterwards whether somebody else was faster.

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::now::{Answer, WithPr, check_open, gone, latest, unclear, whole};
use crate::domain::{Deed, Made, PrId};
use crate::github::error::Failed;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::ports::{Found, Sent};

const EMPTY: &str = "There is no new title. Start this again.";
const CHANGED: &str = "Somebody changed the title of the pull request, so cruisectl leaves it as \
    it is.";

const TITLE: &str = "query Title($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id state title viewerCanUpdate
      renames: timelineItems(last: 100, itemTypes: [RENAMED_TITLE_EVENT]) {
        nodes { ...on RenamedTitleEvent { createdAt previousTitle currentTitle } }
      }
    }
  }
}";
const RETITLE: &str = "mutation Retitle($pr: ID!, $title: String!) {
  updatePullRequest(input: {pullRequestId: $pr, title: $title}) {
    pullRequest {
      title
      renames: timelineItems(last: 1, itemTypes: [RENAMED_TITLE_EVENT]) {
        nodes { ...on RenamedTitleEvent { createdAt previousTitle currentTitle } }
      }
    }
  }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Now {
    id: String,
    state: String,
    title: String,
    viewer_can_update: bool,
    /// GitHub may leave out the list.
    renames: Option<Renames>,
}

#[derive(Deserialize)]
struct Changed {
    title: String,
    renames: Option<Renames>,
}

#[derive(Deserialize)]
struct Renames {
    nodes: Vec<Option<Rename>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rename {
    created_at: Timestamp,
    previous_title: String,
    current_title: String,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let (pr, title, was) = parts(deed)?;
    if title.trim().is_empty() {
        return Err(Failed::Refused(EMPTY.into()));
    }
    let now = read(&hands.reader(), pr).await;
    let now = now.map_err(Failed::before_change)?;
    let now = now.ok_or_else(|| gone(pr))?;
    let latest = latest();
    if now.title == title {
        return Ok(Made::Done);
    }
    check_open(pr, &now.state)?;
    if now.title != was {
        return Err(Failed::Theirs(CHANGED.into()));
    }
    if !now.viewer_can_update {
        let needs = format!("changing the title of {pr}");
        return Err(Failed::MissingRight { needs });
    }
    let variables = json!({"pr": now.id, "title": title});
    let changed = hands.change_until(latest, RETITLE, variables).await?;
    let (mut data, _) = changed.split();
    let changed = data["updatePullRequest"]["pullRequest"].take();
    let changed: Changed = serde_json::from_value(changed).map_err(|_| unclear())?;
    if changed.title != title {
        return Err(unclear());
    }
    // In doubt, a title of somebody else can be gone, and the user has to know.
    let last = changed
        .renames
        .and_then(|renames| renames.nodes.into_iter().flatten().last());
    let is_ours = |last: &Rename| last.current_title == title && last.previous_title == was;
    let is_alone = last.is_some_and(|last| is_ours(&last));
    Ok(if is_alone { Made::Done } else { Made::DoneOver })
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    let (pr, title, was) = parts(deed)?;
    let now = read(on, pr).await?.ok_or_else(|| gone(pr))?;
    Ok(if now.title == title {
        Found::Made(Made::Done)
    } else if now.title == was && !now.can_be_undone(title, sent.since) {
        Found::NotMade(None)
    } else {
        // Somebody wants it as it is now.
        Found::Unclear
    })
}

impl Now {
    /// Whether it can have had this title since then, and somebody took that back.
    fn can_be_undone(&self, title: &str, since: Option<Timestamp>) -> bool {
        let Some(renames) = &self.renames else {
            return true;
        };
        // GitHub names no parts of a second.
        let since = since.and_then(|since| Timestamp::from_second(since.as_second()).ok());
        let mut renames = renames.nodes.iter();
        renames.any(|rename| {
            rename.as_ref().is_none_or(|rename| {
                let is_new = since.is_none_or(|since| rename.created_at >= since);
                is_new && rename.current_title == title
            })
        })
    }
}

async fn read(on: &Reader, pr: &PrId) -> Result<Option<Now>, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let read = on.ask::<Answer<WithPr<Now>>>(TITLE, variables).await?;
    let read = whole(read, |answer| answer.repository.pull_request.is_none())?;
    Ok(read.repository.pull_request)
}

fn parts(deed: &Deed) -> Result<(&PrId, &str, &str), Failed> {
    match deed {
        Deed::Retitle { pr, title, was } => Ok((pr, title, was)),
        _ => Err(Failed::NotSent("This changes no title.".into())),
    }
}

#[cfg(test)]
mod tests;
