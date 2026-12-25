//! Comments, answers, and conversations that are over.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::now::latest;
use crate::domain::{Deed, Made, PrId, RemarkId, SeenRemark, ThreadId};
use crate::github::error::{Failed, unreadable};
use crate::github::one::said::MOST_COMMENTS;
use crate::github::prs::Part;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::owner_and_name;
use crate::ports::{Found, Sent};

/// Without the reviews of others: GitHub shows an unsent one only to its author.
const THREAD_NOW: &str = "query ThreadNow(
  $owner: String!, $name: String!, $number: Int!, $thread: ID!
) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id
      reviews(first: 1, states: PENDING) { totalCount }
    }
  }
  node(id: $thread) {
    ...on PullRequestReviewThread {
      isResolved viewerCanReply viewerCanResolve viewerCanUnresolve
      pullRequest { id }
      comments(first: 1) { nodes { fullDatabaseId } }
      newest: comments(last: 50) {
        totalCount
        nodes { id viewerDidAuthor lastEditedAt }
      }
    }
  }
}";
const TOO_LONG: &str =
    "This conversation is longer than cruisectl reads. Resolve it in the browser.";
const WRITTEN_SINCE: &str = "Somebody has written here since. Look at it again.";
const CHANGED_SINCE: &str = "A comment here was changed since. Look at it again.";
const RESOLVE: &str = "mutation ResolveThread($thread: ID!) {
  resolveReviewThread(input: {threadId: $thread}) { thread { isResolved } }
}";
const REOPEN: &str = "mutation ReopenThread($thread: ID!) {
  unresolveReviewThread(input: {threadId: $thread}) { thread { isResolved } }
}";
const LAST_REPLIES: &str = "query LastReplies($thread: ID!) {
  node(id: $thread) {
    ...on PullRequestReviewThread {
      isResolved
      comments(last: 100) {
        totalCount
        nodes { id createdAt body viewerDidAuthor state }
      }
    }
  }
}";
const LAST_COMMENTS: &str = "query LastComments($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      comments(last: 100) {
        totalCount
        nodes { id createdAt body viewerDidAuthor }
      }
    }
  }
}";

#[derive(Deserialize)]
struct BeforeIt {
    repository: InRepo<Asked>,
    node: Option<Thread>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InRepo<T> {
    pull_request: Option<T>,
}

#[derive(Deserialize)]
struct Asked {
    id: String,
    reviews: Count,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separate facts, as GitHub gives them"
)]
struct Thread {
    is_resolved: bool,
    viewer_can_reply: bool,
    viewer_can_resolve: bool,
    viewer_can_unresolve: bool,
    pull_request: Named,
    comments: Comments,
    newest: Newest,
}

#[derive(Deserialize)]
struct Named {
    id: String,
}

#[derive(Deserialize)]
struct Comments {
    nodes: Vec<Option<Comment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    /// GitHub gives large numbers as texts.
    full_database_id: Option<String>,
}

/// The last comments, the newest one at the end.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Newest {
    total_count: usize,
    nodes: Vec<Option<Written>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Written {
    id: String,
    viewer_did_author: bool,
    last_edited_at: Option<Timestamp>,
}

impl Newest {
    /// Why the user can't have read all of it, if they have seen these. What they have
    /// written since they know anyway. What GitHub doesn't show counts as unread.
    fn unread(&self, seen: &[SeenRemark]) -> Option<&'static str> {
        let as_seen = |x: &Written| seen.iter().find(|seen| seen.id.0 == x.id);
        let mut newest = self.nodes.iter().rev();
        let last = newest.find(|x| {
            let is_own = |x: &Written| x.viewer_did_author && as_seen(x).is_none();
            !x.as_ref().is_some_and(is_own)
        });
        if last.and_then(Option::as_ref).and_then(as_seen).is_none() {
            let is_long = self.total_count > MOST_COMMENTS;
            return Some(if is_long { TOO_LONG } else { WRITTEN_SINCE });
        }
        let mut shown = self.nodes.iter().flatten();
        let is_other = |x: &Written| as_seen(x).is_some_and(|seen| seen.edited != x.last_edited_at);
        shown.any(is_other).then_some(CHANGED_SINCE)
    }
}

#[derive(Deserialize)]
struct Later {
    node: Option<LaterThread>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaterThread {
    is_resolved: bool,
    comments: Part<Said>,
}

#[derive(Deserialize)]
struct LaterPr {
    repository: InRepo<Below>,
}

#[derive(Deserialize)]
struct Below {
    comments: Part<Said>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    id: String,
    created_at: Timestamp,
    body: String,
    viewer_did_author: bool,
    /// Only about lines.
    state: Option<String>,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    match deed {
        Deed::Comment { pr, body } => {
            let (owner, name) = owner_and_name(&pr.repo)?;
            let number = pr.number.to_string();
            let at = ["repos", owner, name, "issues", &number, "comments"];
            write(hands, &at, body).await
        }
        Deed::Reply { pr, thread, body } => reply(hands, pr, thread, body).await,
        Deed::Resolve {
            pr,
            thread,
            resolved,
            seen,
        } => resolve(hands, pr, thread, *resolved, seen).await,
        _ => Err(not_ours()),
    }
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    match deed {
        Deed::Comment { pr, body } => {
            let (owner, name) = owner_and_name(&pr.repo)?;
            let variables = json!({"owner": owner, "name": name, "number": pr.number});
            let (later, _) = on.ask::<LaterPr>(LAST_COMMENTS, variables).await?.split();
            let pr = later.repository.pull_request;
            Ok(pr.map_or(Found::Unclear, |pr| among(&pr.comments, body, sent.since)))
        }
        Deed::Reply { thread, body, .. } => {
            let thread = later(on, thread).await?;
            Ok(thread.map_or(Found::Unclear, |thread| {
                among(&thread.comments, body, sent.since)
            }))
        }
        Deed::Resolve {
            thread, resolved, ..
        } => {
            let thread = later(on, thread).await?;
            Ok(match thread {
                Some(thread) if thread.is_resolved == *resolved => Found::Made(Made::Done),
                Some(_) => Found::NotMade(None),
                None => Found::Unclear,
            })
        }
        _ => Err(not_ours()),
    }
}

/// GitHub takes an answer only below the first comment of a conversation.
async fn reply(
    hands: &Hands<'_>,
    pr: &PrId,
    thread: &ThreadId,
    body: &str,
) -> Result<Made, Failed> {
    let (now, has_pending_review) = read_before(hands, pr, thread).await?;
    let why = if has_pending_review {
        "You began a review on GitHub and didn't send it. Until then, GitHub takes no answer. \
         Open the pull request in the browser and send or delete the review."
    } else if !now.viewer_can_reply {
        "GitHub lets nobody answer here, or not you. The conversation may be locked."
    } else {
        let first = now.comments.nodes.into_iter().flatten().next();
        let first = first.and_then(|first| first.full_database_id);
        let first = first.ok_or_else(|| unreadable().before_change())?;
        let (owner, name) = owner_and_name(&pr.repo)?;
        let number = pr.number.to_string();
        let at = [
            "repos", owner, name, "pulls", &number, "comments", &first, "replies",
        ];
        return write(hands, &at, body).await;
    };
    Err(Failed::NotSent(why.into()))
}

async fn write(hands: &Hands<'_>, at: &[&str], body: &str) -> Result<Made, Failed> {
    #[derive(Deserialize)]
    struct Written {
        node_id: String,
    }
    let answer = hands.send(Method::POST, at, &json!({"body": body})).await?;
    let written = answer.body.map(serde_json::from_value::<Written>);
    match written {
        Some(Ok(written)) => Ok(Made::Commented(RemarkId(written.node_id))),
        _ => Err(unclear()),
    }
}

async fn resolve(
    hands: &Hands<'_>,
    pr: &PrId,
    thread: &ThreadId,
    resolved: bool,
    seen: &[SeenRemark],
) -> Result<Made, Failed> {
    let (now, _) = read_before(hands, pr, thread).await?;
    let latest = latest();
    let unread = now.newest.unread(seen).filter(|_| resolved);
    let why = match (resolved, now.is_resolved) {
        (true, true) => "Somebody has resolved this conversation already.",
        (false, false) => "Somebody has reopened this conversation already.",
        (true, false) if !now.viewer_can_resolve => {
            "GitHub doesn't let you resolve this conversation."
        }
        (false, true) if !now.viewer_can_unresolve => {
            "GitHub doesn't let you reopen this conversation."
        }
        _ => {
            if let Some(why) = unread {
                return Err(Failed::NotSent(why.into()));
            }
            let (mutation, field) = if resolved {
                (RESOLVE, "resolveReviewThread")
            } else {
                (REOPEN, "unresolveReviewThread")
            };
            let changed = hands.change_until(latest, mutation, json!({"thread": thread.0}));
            let changed = changed.await?;
            let (data, _) = changed.split();
            let is_done = data[field]["thread"]["isResolved"] == Value::Bool(resolved);
            return is_done.then_some(Made::Done).ok_or_else(unclear);
        }
    };
    Err(Failed::NotSent(why.into()))
}

/// The conversation right before it is changed, and whether the user has begun a
/// review that isn't sent.
async fn read_before(
    hands: &Hands<'_>,
    pr: &PrId,
    thread: &ThreadId,
) -> Result<(Thread, bool), Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({
        "owner": owner,
        "name": name,
        "number": pr.number,
        "thread": thread.0,
    });
    let read = hands.reader().ask::<BeforeIt>(THREAD_NOW, variables).await;
    let (read, _) = read.map_err(Failed::before_change)?.split();
    let pr = read.repository.pull_request;
    match (pr, read.node) {
        (Some(pr), Some(thread)) if thread.pull_request.id == pr.id => {
            Ok((thread, pr.reviews.total_count > 0))
        }
        _ => {
            let why = "This conversation isn't on GitHub any more. Look at it again.";
            Err(Failed::NotSent(why.into()))
        }
    }
}

async fn later(on: &Reader, thread: &ThreadId) -> Result<Option<LaterThread>, Failed> {
    let variables = json!({"thread": thread.0});
    let (later, _) = on.ask::<Later>(LAST_REPLIES, variables).await?.split();
    Ok(later.node)
}

/// Only a single comment of the user since then with the same text is surely the one.
fn among(comments: &Part<Said>, body: &str, since: Option<Timestamp>) -> Found {
    // GitHub names whole seconds only.
    let since = since.and_then(|since| Timestamp::from_second(since.as_second()).ok());
    let Some(since) = since else {
        return Found::Unclear;
    };
    let is_draft = |said: &Said| said.state.as_deref() == Some("PENDING");
    let is_own =
        |said: &&Said| said.viewer_did_author && !is_draft(said) && said.created_at >= since;
    let own = || comments.nodes.iter().flatten().filter(is_own);
    if text(body).is_empty() {
        // The log forgets what was written.
        let is_unclear = own().next().is_some() || may_hide(comments, since);
        return if is_unclear {
            Found::Unclear
        } else {
            Found::NotMade(None)
        };
    }
    let mut same = own().filter(|said| text(&said.body) == text(body));
    match (same.next(), same.next()) {
        (Some(one), None) => Found::Made(Made::Commented(RemarkId(one.id.clone()))),
        (Some(_), Some(_)) => Found::Unclear,
        (None, _) if may_hide(comments, since) => Found::Unclear,
        (None, _) => Found::NotMade(None),
    }
}

/// Whether there may be more comments since then than GitHub gave.
fn may_hide(comments: &Part<Said>, since: Timestamp) -> bool {
    let mut known = comments.nodes.iter().flatten();
    !comments.is_whole() && known.all(|said| said.created_at >= since)
}

/// GitHub can change how lines end, and what is around the text.
fn text(body: &str) -> String {
    body.replace("\r\n", "\n").trim().to_string()
}

fn unclear() -> Failed {
    Failed::NoAnswer("GitHub didn't say what became of this.".into())
}

fn not_ours() -> Failed {
    Failed::NotSent("This has nothing to do with comments.".into())
}

#[cfg(test)]
mod tests;
