//! Asks Copilot for a review, which can cost money.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::now::{latest, read_before};
use super::review::{about, whole_seconds};
use crate::domain::{Deed, Effort, Made, is_copilot};
use crate::github::error::Failed;
use crate::github::line::COPILOT_LIMIT;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::ports::{Found, Sent};

/// What GitHub answers while Copilot still has a review to do. Then it doesn't begin
/// another one.
const PENDING: u16 = 409;

const LAST_WISHES: &str = "query LastWishes($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      timelineItems(last: 50, itemTypes: [REVIEW_REQUESTED_EVENT]) {
        nodes { ...on ReviewRequestedEvent {
          createdAt
          actor { ...on User { databaseId } }
          requestedReviewer { ...on Bot { login } }
        } }
      }
    }
  }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wishes {
    timeline_items: Nodes,
}

#[derive(Deserialize)]
struct Nodes {
    nodes: Vec<Option<Event>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    created_at: Option<Timestamp>,
    actor: Option<Actor>,
    requested_reviewer: Option<Bot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Actor {
    database_id: Option<u64>,
}

#[derive(Deserialize)]
struct Bot {
    login: Option<String>,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let Deed::AskCopilot { pr, head, effort } = deed else {
        return Err(not_ours());
    };
    let (owner, name) = owner_and_name(&pr.repo)?;
    let number = pr.number.to_string();
    let at = [
        "repos",
        owner,
        name,
        "pulls",
        &number,
        "copilot-code-review",
    ];
    let effort = match effort {
        Effort::Lite => "lite",
        Effort::Balanced => "balanced",
        Effort::Max => "max",
    };
    let body = json!({"review_effort": effort});
    read_before(hands, pr, head).await?;
    let sent = hands.send_or(Method::POST, &at, &body, is_told, latest());
    let answer = sent.await?;
    let body = answer.body.unwrap_or_default();
    match why_not(&body, &pr.repo) {
        Some(why) => Err(Failed::Refused(why)),
        None => Ok(Made::Done),
    }
}

/// Whether this refusal says for sure what became of the wish.
fn is_told(status: u16, body: &Value) -> bool {
    status == PENDING || why_not(body, "").is_some()
}

/// Why nobody was asked, by the reason that GitHub keeps stable. `None` if it is unknown,
/// or if the words of GitHub say more.
fn why_not(body: &Value, repo: &str) -> Option<String> {
    let without = "or review it without Copilot.";
    let plan = format!("Look at your Copilot plan on GitHub, {without}");
    Some(match body["failure_reason"].as_str()? {
        "NO_QUOTA_REMAINING" => format!("You have no reviews by Copilot left. {plan}"),
        "ACTOR_INELIGIBLE" => format!("Your account can't ask Copilot for reviews. {plan}"),
        "LICENSED_ORGANIZATION_UNAVAILABLE" => {
            format!("The organization that gives you Copilot isn't available. {plan}")
        }
        "REPOSITORY_INELIGIBLE" | "APP_NOT_INSTALLED" => {
            format!("Copilot can't review in {repo}. Ask its owner to turn that on, {without}")
        }
        "ACTOR_FLAGGED" => format!(
            "GitHub has blocked you or the owner of {repo} for this. Ask the support of GitHub, \
             {without}"
        ),
        COPILOT_LIMIT => "Copilot was asked for too many reviews. Try again later.".into(),
        "REQUEST_FAILED" | "REVIEWER_UNAVAILABLE" | "REQUEST_UNAVAILABLE" => {
            "Copilot can't review right now. Try again later.".into()
        }
        _ => return None,
    })
}

/// Looks for the wish, and never sends anything. What isn't found may still be on its
/// way, so only the user can say that it isn't.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    let Deed::AskCopilot { pr, .. } = deed else {
        return Err(not_ours());
    };
    let Some(since) = whole_seconds(sent.since) else {
        return Ok(Found::Unclear);
    };
    let wishes = about::<Wishes>(on, pr, LAST_WISHES).await?;
    let is_mine = |event: &Event| {
        let by = event.actor.as_ref().and_then(|by| by.database_id);
        let by = by.map(|by| by.to_string());
        let whom = event.requested_reviewer.as_ref();
        let whom = whom.and_then(|whom| whom.login.as_ref());
        by.is_some_and(|by| by == on.me().id || sent.earlier.contains(&by))
            && whom.is_some_and(|whom| is_copilot(whom))
            && event.created_at.is_some_and(|at| at >= since)
    };
    let is_there = wishes.timeline_items.nodes.iter().flatten().any(is_mine);
    Ok(if is_there {
        Found::Made(Made::Done)
    } else {
        Found::Unclear
    })
}

fn not_ours() -> Failed {
    Failed::NotSent("This is no wish for Copilot.".into())
}

#[cfg(test)]
mod tests;
