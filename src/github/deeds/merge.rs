//! Merges a pull request, and deletes its branch afterwards.
//!
//! GitHub takes on a merge and does it later, so its first answer is only an ID to ask
//! for the result with.

use jiff::{SignedDuration, Timestamp};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::now::{Answer, Count, WithPr, check, gone, latest, moved, unclear, whole};
use crate::domain::{Deed, Made, MergeMethod, PrId, Sha};
use crate::github::error::Failed;
use crate::github::log_text::tidy;
use crate::github::merge_plan::Ways;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::{check_ref, owner_and_name};
use crate::ports::{Found, Sent};

const MERGE_NOW: &str = "query MergeNow($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed
    pullRequest(number: $number) {
      state isDraft headRefOid baseRefName isInMergeQueue isMergeQueueEnabled stack { number }
    }
  }
}";
const MERGE_LATER: &str = "query MergeLater($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      state headRefOid baseRefName isInMergeQueue mergeCommit { oid }
    }
  }
}";
/// The other pull requests that go into the branch or come from it would be closed.
const BRANCH_NOW: &str = "query BranchNow(
  $owner: String!, $name: String!, $number: Int!, $branch: String!, $ref: String!
) {
  repository(owner: $owner, name: $name) {
    id
    defaultBranchRef { name }
    ref(qualifiedName: $ref) { target { oid } }
    into: pullRequests(baseRefName: $branch, states: OPEN, first: 1) { totalCount }
    from: pullRequests(headRefName: $branch, states: OPEN, first: 1) { totalCount }
    pullRequest(number: $number) { state headRefOid headRefName isCrossRepository }
  }
}";
/// GitHub compares the commit itself, so no work can get lost between a look and this.
const DELETE_BRANCH: &str = "mutation DeleteBranch(
  $repo: ID!, $branch: GitRefname!, $head: GitObjectID!, $none: GitObjectID!
) {
  updateRefs(input: {
    repositoryId: $repo, refUpdates: [{name: $branch, beforeOid: $head, afterOid: $none}]
  }) { clientMutationId }
}";
const OTHER_BASE: &str = "It goes into another branch now. Look at it again.";
/// For so long, GitHub tells what became of a merge that it took on.
const KEPT: SignedDuration = SignedDuration::from_hours(24);
/// Git's way to say that there is no commit.
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Before {
    #[serde(flatten)]
    allowed: Ways,
    pull_request: Option<ToMerge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToMerge {
    state: String,
    is_draft: bool,
    head_ref_oid: String,
    base_ref_name: String,
    is_in_merge_queue: bool,
    is_merge_queue_enabled: bool,
    stack: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Later {
    state: String,
    head_ref_oid: String,
    base_ref_name: String,
    is_in_merge_queue: bool,
    merge_commit: Option<Oid>,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithBranch {
    id: String,
    default_branch_ref: Option<Named>,
    r#ref: Option<Branch>,
    into: Count,
    from: Count,
    pull_request: Option<Merged>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Branch {
    target: Option<Oid>,
}

impl WithBranch {
    /// The commit that the branch is at, if there is one.
    fn at(&self) -> Option<&str> {
        let target = self.r#ref.as_ref()?.target.as_ref();
        Some(target.map_or("", |target| &target.oid))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Merged {
    state: String,
    head_ref_oid: String,
    head_ref_name: String,
    is_cross_repository: bool,
}

/// What GitHub says about a merge that it took on.
#[derive(Deserialize)]
struct Outcome {
    status: String,
    #[serde(default)]
    details: Details,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    message: Option<String>,
    uuid: Option<String>,
    sha: Option<String>,
    merge_method: Option<String>,
    expected_head_sha: Option<String>,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    match deed {
        Deed::Merge {
            pr,
            head,
            base,
            method,
            title,
            body,
        } => merge(hands, pr, (head, base), *method, (title, body)).await,
        Deed::DeleteBranch { pr, branch, head } => delete(hands, pr, branch, head).await,
        _ => Err(not_ours()),
    }
}

/// Looks for the deed, and never sends anything.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    match deed {
        Deed::Merge { pr, head, base, .. } => find_merge(on, pr, (head, base), sent).await,
        Deed::DeleteBranch { pr, branch, head } => {
            let now = branch_now(on, pr, branch).await?;
            Ok(match now.at() {
                None => Found::Made(Made::Done),
                Some(at) if at == head.0 => Found::NotMade(None),
                Some(_) => Found::NotMade(Some("The branch has new commits.".into())),
            })
        }
        _ => Err(not_ours()),
    }
}

/// GitHub itself compares only the commit, so all else is read right before. A gap
/// remains: if somebody gives the pull request another target within
/// [`FRESH`](super::now::FRESH) and the way to GitHub, it goes into that one.
/// [`find_merge`] notices it if it has to look for the merge.
async fn merge(
    hands: &Hands<'_>,
    id: &PrId,
    (head, base): (&Sha, &str),
    method: Option<MergeMethod>,
    (title, text): (&str, &str),
) -> Result<Made, Failed> {
    let (owner, name) = owner_and_name(&id.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": id.number});
    let reader = hands.reader();
    let read = reader.ask::<Answer<Before>>(MERGE_NOW, variables).await;
    let latest = latest();
    let now = read.and_then(|now| whole(now, |now| now.repository.pull_request.is_none()));
    let now = now.map_err(Failed::before_change)?;
    let pr = now.repository.pull_request.as_ref();
    let pr = pr.ok_or_else(|| gone(id))?;
    check(id, &pr.state, &pr.head_ref_oid, head)?;
    let why = if pr.base_ref_name != base {
        OTHER_BASE.into()
    } else if pr.is_draft {
        format!("{id} is a draft. Send it to the team first.")
    } else if pr.is_in_merge_queue {
        format!("{id} is in the merge queue already.")
    } else if pr.stack.is_some() {
        format!(
            "{id} is part of a stack, and a merge would take others along. Merge it in the \
             browser."
        )
    } else if pr.is_merge_queue_enabled && method.is_some() {
        format!("{id} has to go through a merge queue now. Look at it again.")
    } else if !pr.is_merge_queue_enabled && method.is_none() {
        "There is no merge queue any more. Look at it again.".into()
    } else if method.is_some_and(|method| !now.repository.allowed.has(method)) {
        let repo = &id.repo;
        format!("{repo} doesn't allow this way of merging any more. Look at it again.")
    } else {
        // GitHub also has a way around the rules of a repo, which is never used here.
        let mut body = json!({"sha": head.0});
        body["merge_action"] = "merge_queue".into();
        if let Some(method) = method {
            body["merge_action"] = "direct_merge".into();
            body["merge_method"] = name_of(method).into();
            if method != MergeMethod::Rebase {
                body["commit_title"] = title.into();
                body["commit_message"] = text.into();
            }
        }
        let number = id.number.to_string();
        let at = ["repos", owner, name, "pulls", &number, "merge-async"];
        let is_pending = |status, body: &Value| status == 409 && body["status"] == "pending";
        let sent = hands.send_or(Method::PUT, &at, &body, is_pending, latest);
        let answer = sent.await?;
        let outcome = answer.body.map(serde_json::from_value::<Outcome>);
        let Some(Ok(outcome)) = outcome else {
            return Err(unclear());
        };
        if answer.status == 409 && !outcome.is_about(head, method) {
            let why = "Another merge of this pull request is on its way already. Wait for its end.";
            return Err(Failed::Conflict(why.into()));
        }
        return match found(outcome, None) {
            Found::Made(made) => Ok(made),
            Found::NotMade(Some(why)) => Err(Failed::Refused(why)),
            Found::NotMade(None) | Found::Unclear => Err(unclear()),
        };
    };
    Err(Failed::NotSent(why))
}

impl Outcome {
    /// Whether it is the merge that the user wants. A queue has a way of its own.
    fn is_about(&self, head: &Sha, method: Option<MergeMethod>) -> bool {
        let details = &self.details;
        let its = details.merge_method.as_deref();
        details.expected_head_sha.as_ref() == Some(&head.0)
            && its.is_none_or(|its| method.is_none_or(|method| its == name_of(method)))
    }
}

fn name_of(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    }
}

/// `id` is the one that GitHub was asked with.
fn found(outcome: Outcome, id: Option<&str>) -> Found {
    let details = outcome.details;
    match outcome.status.as_str() {
        "pending" => {
            let id = details.uuid.or(id.map(Into::into));
            Found::Made(Made::Pending(id))
        }
        "merged" => match details.sha {
            Some(sha) => Found::Made(Made::Merged(Sha(sha))),
            None => Found::Unclear,
        },
        "enqueued" => Found::Made(Made::Queued),
        "failed" => Found::NotMade(details.message.map(|why| tidy(&why))),
        _ => Found::Unclear,
    }
}

async fn find_merge(
    on: &Reader,
    pr: &PrId,
    (head, base): (&Sha, &str),
    sent: &Sent,
) -> Result<Found, Failed> {
    let id = sent.id.as_deref();
    let (owner, name) = owner_and_name(&pr.repo)?;
    let number = pr.number.to_string();
    if let Some(id) = id {
        let at = ["repos", owner, name, "pulls", &number, "merge-async", id];
        match on.get::<Value>(&at, &[]).await {
            Ok(read) => {
                let (read, _) = read.into_inner().as_ref().clone().split();
                let outcome = serde_json::from_value(read);
                return Ok(outcome.map_or(Found::Unclear, |outcome| found(outcome, Some(id))));
            }
            Err(Failed::NotFound) => {}
            Err(why) => return Err(why),
        }
    }
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let read = on.ask::<Answer<WithPr<Later>>>(MERGE_LATER, variables);
    let read = whole(read.await?, |now| now.repository.pull_request.is_none())?;
    let Some(pr) = read.repository.pull_request else {
        return Ok(Found::Unclear);
    };
    let is_same = pr.head_ref_oid == head.0;
    // Older ones don't say into which branch it should go.
    let is_same_base = base.is_empty() || pr.base_ref_name == base;
    let not_made = |why: &str| Found::NotMade(Some(why.into()));
    Ok(match (pr.state.as_str(), pr.merge_commit) {
        ("MERGED", _) if !is_same => {
            not_made("It was merged with other commits than those you saw.")
        }
        ("MERGED", _) if !is_same_base => {
            not_made("It was merged into another branch than the one you saw.")
        }
        ("MERGED", Some(commit)) => Found::Made(Made::Merged(Sha(commit.oid))),
        ("CLOSED", _) => not_made("It was closed without a merge."),
        ("OPEN", _) if !is_same => {
            not_made("It has other commits now than those you saw, and wasn't merged.")
        }
        ("OPEN", _) if pr.is_in_merge_queue => Found::Made(Made::Queued),
        ("OPEN", _) if id.is_some() && is_forgotten(sent) => Found::NotMade(None),
        // GitHub can still have it before it, and tells nothing about its ID.
        _ => Found::Unclear,
    })
}

/// Whether GitHub doesn't know the ID just because of the time.
fn is_forgotten(sent: &Sent) -> bool {
    let age = sent
        .since
        .map(|since| Timestamp::now().duration_since(since));
    age.is_some_and(|age| age >= KEPT)
}

async fn branch_now(on: &Reader, pr: &PrId, branch: &str) -> Result<WithBranch, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    check_ref(branch)?;
    let variables = json!({
        "owner": owner,
        "name": name,
        "number": pr.number,
        "branch": branch,
        "ref": format!("refs/heads/{branch}"),
    });
    let read = on.ask::<Answer<WithBranch>>(BRANCH_NOW, variables).await?;
    Ok(whole(read, |now| now.repository.pull_request.is_none())?.repository)
}

async fn delete(hands: &Hands<'_>, id: &PrId, branch: &str, head: &Sha) -> Result<Made, Failed> {
    let read = branch_now(&hands.reader(), id, branch).await;
    let latest = latest();
    let now = read.map_err(Failed::before_change)?;
    let pr = now.pull_request.as_ref().ok_or_else(|| gone(id))?;
    let default = now.default_branch_ref.as_ref();
    let why = if pr.state != "MERGED" {
        format!("{id} isn't merged, so its branch stays.")
    } else if pr.head_ref_oid != head.0 {
        return Err(moved(id));
    } else if pr.is_cross_repository || pr.head_ref_name != branch {
        format!("This isn't the branch of {id}.")
    } else if default.is_none() {
        "Nobody knows which branch is the default one, so this one stays.".into()
    } else if default.is_some_and(|default| default.name == branch) {
        "This is the default branch, so it stays.".into()
    } else if now.at().is_none() {
        "The branch is gone already. GitHub can delete it on its own.".into()
    } else if now.at() != Some(&head.0) {
        "The branch has commits that weren't merged, so it stays.".into()
    } else if now.into.total_count + now.from.total_count > 0 {
        "Another open pull request needs this branch, so it stays.".into()
    } else {
        let variables = json!({
            "repo": now.id,
            "branch": format!("refs/heads/{branch}"),
            "head": head.0,
            "none": NO_COMMIT,
        });
        let _ = hands.change_until(latest, DELETE_BRANCH, variables).await?;
        return Ok(Made::Done);
    };
    Err(Failed::NotSent(why))
}

fn not_ours() -> Failed {
    Failed::NotSent("This has nothing to do with a merge.".into())
}

#[cfg(test)]
mod tests;
