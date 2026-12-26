//! Reviews a pull request, and asks others to.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::now::{self, Answer, Count, WithPr, gone, latest, read_before, unclear, whole};
use crate::domain::{
    Deed, Effort, Hunk, LineRemark, Made, PrId, ReviewKind, Sha, Side, in_quotes, is_copilot,
};
use crate::github::error::Failed;
use crate::github::found::Found as Read;
use crate::github::log_text::tidy;
use crate::github::patch::patch;
use crate::github::prs::Part;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::github::writing::WHOLE;
use crate::ports::{Found, Sent};

/// It has a question of its own, which says so.
const COPILOT: &str = "Choose Copilot in its own field, because it can cost money.";
/// GitHub lists no more.
const MOST_FILES: usize = 3000;

const MARK_READY: &str = "mutation MarkReady($pr: ID!) {
  markPullRequestReadyForReview(input: {pullRequestId: $pr}) { pullRequest { isDraft } }
}";
const CONVERT_TO_DRAFT: &str = "mutation ConvertToDraft($pr: ID!) {
  convertPullRequestToDraft(input: {pullRequestId: $pr}) { pullRequest { isDraft } }
}";
const LAST_REVIEWS: &str = "query LastReviews($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      reviews(last: 100) {
        totalCount
        nodes {
          state body viewerDidAuthor submittedAt commit { oid } comments { totalCount }
        }
      }
    }
  }
}";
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

/// A changed file, with its real name.
#[derive(Deserialize)]
struct File {
    filename: String,
    patch: Option<String>,
}

#[derive(Deserialize)]
struct Reviews {
    reviews: Part<Given>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Given {
    state: String,
    body: String,
    viewer_did_author: bool,
    /// Not there until it is sent.
    submitted_at: Option<Timestamp>,
    commit: Option<Oid>,
    comments: Count,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

/// Whoever was asked and hasn't answered yet.
#[derive(Clone, Deserialize)]
struct Asked {
    #[serde(alias = "requested_reviewers")]
    users: Vec<User>,
    #[serde(alias = "requested_teams")]
    teams: Vec<Team>,
}

#[derive(Clone, Deserialize)]
struct User {
    login: String,
}

#[derive(Clone, Deserialize)]
struct Team {
    slug: String,
}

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
    match deed {
        Deed::Review {
            pr,
            head,
            verdict,
            body,
            lines,
        } => review(hands, pr, head, *verdict, (body, lines)).await,
        Deed::SetDraft { pr, head, draft } => set_draft(hands, pr, head, *draft).await,
        Deed::AskReviewers { pr, head, people } => ask(hands, pr, head, people).await,
        Deed::AskCopilot { pr, head, effort } => {
            read_before(hands, pr, head).await?;
            let latest = latest();
            let effort = match effort {
                Effort::Lite => "lite",
                Effort::Balanced => "balanced",
                Effort::Max => "max",
            };
            let body = json!({"review_effort": effort});
            post(hands, pr, "copilot-code-review", &body, latest).await?;
            Ok(Made::Done)
        }
        _ => Err(not_ours()),
    }
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    match deed {
        Deed::Review {
            pr,
            head,
            verdict,
            body,
            lines,
        } => {
            let of = (*verdict, body.as_str(), lines.len());
            find_review(on, pr, head, of, sent.since).await
        }
        Deed::SetDraft { pr, draft, .. } => Ok(match now::read(on, pr).await? {
            Some(now) if now.is_draft == *draft => Found::Made(Made::Done),
            Some(_) => Found::NotMade(None),
            None => Found::Unclear,
        }),
        Deed::AskReviewers { pr, people, .. } => {
            let (owner, name) = owner_and_name(&pr.repo)?;
            let number = pr.number.to_string();
            let at = [
                "repos",
                owner,
                name,
                "pulls",
                &number,
                "requested_reviewers",
            ];
            let read = on.get::<Asked>(&at, &[]).await?.into_inner();
            let Read::Whole(asked) = &*read else {
                return Ok(Found::Unclear);
            };
            let count = people.iter().filter(|who| asked.has(who)).count();
            Ok(match count {
                0 => Found::NotMade(None),
                count if count == people.len() => Found::Made(Made::Done),
                _ => Found::Unclear,
            })
        }
        Deed::AskCopilot { pr, .. } => find_wish(on, pr, sent.since).await,
        _ => Err(not_ours()),
    }
}

async fn review(
    hands: &Hands<'_>,
    pr: &PrId,
    head: &Sha,
    verdict: ReviewKind,
    (text, lines): (&str, &[LineRemark]),
) -> Result<Made, Failed> {
    let now = read_before(hands, pr, head).await?;
    let why = if now.viewer_did_author && verdict != ReviewKind::Comment {
        "This is your own pull request. GitHub lets you only comment on it."
    } else if now.reviews.total_count > 0 {
        "You began a review on GitHub and didn't send it. Send or delete it there first."
    } else {
        let event = match verdict {
            ReviewKind::Approve => "APPROVE",
            ReviewKind::RequestChanges => "REQUEST_CHANGES",
            ReviewKind::Comment => "COMMENT",
        };
        let mut body = json!({"commit_id": head.0, "event": event});
        if !text.trim().is_empty() {
            body["body"] = text.into();
        }
        if !lines.is_empty() {
            body["comments"] = notes(&hands.reader(), pr, lines).await?.into();
        }
        // It names its commit, so it can't get old while it waits.
        let latest = Instant::now() + WHOLE;
        let answer = post(hands, pr, "reviews", &body, latest).await?;
        let is_there = answer.is_some_and(|answer| answer["id"].is_u64());
        return is_there.then_some(Made::Done).ok_or_else(unclear);
    };
    Err(Failed::NotSent(why.into()))
}

/// The notes as GitHub wants them. It refuses the whole review for one that is about
/// no line of the change, and doesn't say which one.
async fn notes(on: &Reader, pr: &PrId, lines: &[LineRemark]) -> Result<Vec<Value>, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let number = pr.number.to_string();
    let at = ["repos", owner, name, "pulls", &number, "files"];
    let read = on.pages::<File>(&at, &[], MOST_FILES).await;
    let (files, _) = read.map_err(Failed::before_change)?.split();
    lines
        .iter()
        .map(|note| {
            let file = file_of(note, &files)?;
            let hunks = file.patch.as_deref().map(patch);
            let hunks = hunks.and_then(Result::ok).unwrap_or_default();
            if !hunks.iter().any(|hunk| has(hunk, note)) {
                return Err(outside(note));
            }
            let side = match note.side {
                Side::Old => "LEFT",
                Side::New => "RIGHT",
            };
            let mut sent = json!({
                "path": file.filename, "body": note.body, "line": note.line, "side": side,
            });
            if let Some(from) = note.from.filter(|from| *from != note.line) {
                sent["start_line"] = from.into();
                sent["start_side"] = side.into();
            }
            Ok(sent)
        })
        .collect()
}

/// The user saw a path without what can't be shown, and two can look alike then.
fn file_of<'a>(note: &LineRemark, files: &'a [File]) -> Result<&'a File, Failed> {
    let mut same = files
        .iter()
        .filter(|file| tidy(&file.filename) == note.path);
    match (same.next(), same.next()) {
        (Some(file), None) => Ok(file),
        (None, _) => Err(outside(note)),
        _ => Err(Failed::NotSent(format!(
            "Several files look like {}, so nobody knows which one the note is about.",
            in_quotes(&note.path)
        ))),
    }
}

fn outside(note: &LineRemark) -> Failed {
    let (path, line) = (in_quotes(&note.path), note.line);
    Failed::NotSent(format!(
        "The note on {path}, line {line}, isn't about a changed part any more."
    ))
}

/// Whether all lines of the note are in this part.
fn has(hunk: &Hunk, note: &LineRemark) -> bool {
    let has_line = |line: u32| {
        let mut rows = hunk.lines.iter();
        rows.any(|row| match note.side {
            Side::Old => row.old == Some(line),
            Side::New => row.new == Some(line),
        })
    };
    has_line(note.line) && note.from.is_none_or(has_line)
}

async fn set_draft(hands: &Hands<'_>, pr: &PrId, head: &Sha, draft: bool) -> Result<Made, Failed> {
    let now = read_before(hands, pr, head).await?;
    let latest = latest();
    if now.is_draft == draft {
        let why = if draft {
            format!("{pr} is a draft already.")
        } else {
            format!("{pr} is no draft any more.")
        };
        return Err(Failed::NotSent(why));
    }
    let (mutation, field) = if draft {
        (CONVERT_TO_DRAFT, "convertPullRequestToDraft")
    } else {
        (MARK_READY, "markPullRequestReadyForReview")
    };
    let changed = hands.change_until(latest, mutation, json!({"pr": now.id}));
    let changed = changed.await?;
    let (data, _) = changed.split();
    let is_done = data[field]["pullRequest"]["isDraft"] == draft;
    is_done.then_some(Made::Done).ok_or_else(unclear)
}

async fn ask(hands: &Hands<'_>, pr: &PrId, head: &Sha, people: &[String]) -> Result<Made, Failed> {
    let (owner, _) = owner_and_name(&pr.repo)?;
    let (mut logins, mut teams) = (Vec::new(), Vec::new());
    for who in people {
        if is_copilot(who) {
            return Err(Failed::NotSent(COPILOT.into()));
        }
        match who.split_once('/') {
            None => logins.push(who.as_str()),
            Some((org, team)) if org.eq_ignore_ascii_case(owner) => teams.push(team),
            Some(_) => {
                let why = format!("{who} isn't a team of {owner}.");
                return Err(Failed::NotSent(why));
            }
        }
    }
    read_before(hands, pr, head).await?;
    let latest = latest();
    let body = json!({"reviewers": logins, "team_reviewers": teams});
    let answer = post(hands, pr, "requested_reviewers", &body, latest).await?;
    let asked = answer.and_then(|answer| serde_json::from_value::<Asked>(answer).ok());
    let is_done = asked.is_some_and(|asked| people.iter().all(|who| asked.has(who)));
    is_done.then_some(Made::Done).ok_or_else(unclear)
}

impl Asked {
    /// A team is named with its organization.
    fn has(&self, who: &str) -> bool {
        match who.split_once('/') {
            Some((_, team)) => self.teams.iter().any(|x| x.slug.eq_ignore_ascii_case(team)),
            None => self.users.iter().any(|x| x.login.eq_ignore_ascii_case(who)),
        }
    }
}

async fn post(
    hands: &Hands<'_>,
    pr: &PrId,
    what: &str,
    body: &Value,
    latest: Instant,
) -> Result<Option<Value>, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let number = pr.number.to_string();
    let at = ["repos", owner, name, "pulls", &number, what];
    Ok(hands
        .send_until(latest, Method::POST, &at, body)
        .await?
        .body)
}

/// Only a single review of the user since then that says all the same is surely the
/// one.
async fn find_review(
    on: &Reader,
    pr: &PrId,
    head: &Sha,
    (verdict, text, notes): (ReviewKind, &str, usize),
    since: Option<Timestamp>,
) -> Result<Found, Failed> {
    let Some(since) = whole_seconds(since) else {
        return Ok(Found::Unclear);
    };
    let reviews = about::<Reviews>(on, pr, LAST_REVIEWS).await?.reviews;
    let state = match verdict {
        ReviewKind::Approve => "APPROVED",
        ReviewKind::RequestChanges => "CHANGES_REQUESTED",
        ReviewKind::Comment => "COMMENTED",
    };
    let is_new = |given: &Given| given.submitted_at.is_some_and(|at| at >= since);
    let is_alike = |given: &&Given| {
        let is_of_head = given.commit.as_ref().is_some_and(|of| of.oid == head.0);
        given.viewer_did_author && is_new(given) && given.state == state && is_of_head
    };
    let known = || reviews.nodes.iter().flatten();
    let mut alike = known().filter(is_alike);
    Ok(match (alike.next(), alike.next()) {
        (Some(one), None) if same(&one.body, text) && one.comments.total_count == notes => {
            Found::Made(Made::Done)
        }
        (Some(_), _) => Found::Unclear,
        // There may be more since then than GitHub gave.
        (None, _) if !reviews.is_whole() && known().all(is_new) => Found::Unclear,
        (None, _) => Found::NotMade(None),
    })
}

/// GitHub can change how lines end, and what is around the text.
fn same(one: &str, other: &str) -> bool {
    let plain = |text: &str| text.replace("\r\n", "\n").trim().to_string();
    plain(one) == plain(other)
}

/// A review by Copilot costs money. What isn't found may still be on its way, so only
/// the user can say that it isn't.
async fn find_wish(on: &Reader, pr: &PrId, since: Option<Timestamp>) -> Result<Found, Failed> {
    let Some(since) = whole_seconds(since) else {
        return Ok(Found::Unclear);
    };
    let wishes = about::<Wishes>(on, pr, LAST_WISHES).await?;
    let is_mine = |event: &Event| {
        let by = event.actor.as_ref().and_then(|by| by.database_id);
        let whom = event.requested_reviewer.as_ref();
        let whom = whom.and_then(|whom| whom.login.as_ref());
        by.is_some_and(|by| by.to_string() == on.me().id)
            && whom.is_some_and(|whom| whom.to_lowercase().starts_with("copilot"))
            && event.created_at.is_some_and(|at| at >= since)
    };
    let is_there = wishes.timeline_items.nodes.iter().flatten().any(is_mine);
    Ok(if is_there {
        Found::Made(Made::Done)
    } else {
        Found::Unclear
    })
}

/// What GitHub says about the pull request to this question.
async fn about<T>(on: &Reader, pr: &PrId, question: &'static str) -> Result<T, Failed>
where
    T: serde::de::DeserializeOwned + Send + 'static,
{
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let read = on.ask::<Answer<WithPr<T>>>(question, variables).await?;
    let read = whole(read, |answer| answer.repository.pull_request.is_none())?;
    read.repository.pull_request.ok_or_else(|| gone(pr))
}

/// GitHub names no parts of a second.
fn whole_seconds(since: Option<Timestamp>) -> Option<Timestamp> {
    since.and_then(|since| Timestamp::from_second(since.as_second()).ok())
}

fn not_ours() -> Failed {
    Failed::NotSent("This has nothing to do with a review.".into())
}

#[cfg(test)]
mod tests;
