//! Opens a pull request.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::now::{Answer, latest, unclear, whole};
use crate::clean::clean_draft;
use crate::domain::pr_text::{TemplateAt, choose_template};
use crate::domain::{Deed, Made, NewPr, PrId, Sha};
use crate::github::cloud::not_yet;
use crate::github::error::Failed;
use crate::github::found::Found as Read;
use crate::github::log_text::tidy;
use crate::github::reader::{Hands, Reader};
use crate::github::workflows::{check_ref, owner_and_name};
use crate::ports::{Found, Sent};

/// Of one branch. Nobody has more of them.
const MOST: usize = 100;

/// How GitHub begins its answer if the plan of the owner has no drafts for this repo.
const NO_DRAFTS: &str = "draft pull requests are not supported";
const NO_DRAFT: &str = "This repo can't have draft pull requests, so nothing was opened. Open the \
    pull request yourself on GitHub.";

const NEW_PR: &str = "query NewPr(
  $owner: String!, $name: String!, $branch: String!, $ref: String!
) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef {
      name
      compare(headRef: $ref) {
        aheadBy
        commits(last: 1) { nodes { messageHeadline messageBody } }
      }
    }
    ref(qualifiedName: $ref) { target { oid } }
    pullRequests(headRefName: $branch, states: OPEN, first: 20) {
      nodes { number isCrossRepository }
    }
    pullRequestTemplates { filename body }
  }
}";

/// A pull request in a list.
#[derive(Clone, Deserialize)]
struct Listed {
    number: u32,
    state: String,
    created_at: Timestamp,
    user: Option<User>,
    head: Branch,
    base: Branch,
}

#[derive(Clone, Deserialize)]
struct User {
    id: u64,
}

#[derive(Clone, Deserialize)]
struct Branch {
    r#ref: String,
}

#[derive(Deserialize)]
struct Opened {
    number: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    default_branch_ref: Option<Default>,
    r#ref: Option<Ref>,
    pull_requests: Nodes<Open>,
    pull_request_templates: Option<Vec<Template>>,
}

#[derive(Deserialize)]
struct Default {
    name: String,
    compare: Option<Comparison>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comparison {
    ahead_by: u32,
    commits: Nodes<Commit>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<Option<T>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    message_headline: String,
    message_body: String,
}

#[derive(Deserialize)]
struct Ref {
    target: Option<Oid>,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Open {
    number: u32,
    is_cross_repository: bool,
}

#[derive(Deserialize)]
struct Template {
    filename: Option<String>,
    body: Option<String>,
}

pub(super) async fn make(hands: &Hands<'_>, deed: &Deed) -> Result<Made, Failed> {
    let Deed::Open {
        repo,
        branch,
        base,
        title,
        body,
        draft,
    } = deed
    else {
        return not_yet().await;
    };
    let (owner, name) = owner_and_name(repo)?;
    check_ref(branch)?;
    check_ref(base)?;
    let known = of_branch(&hands.reader(), repo, branch, "open").await;
    let (known, _) = known.map_err(Failed::before_change)?.split();
    if let Some(known) = known.first() {
        let id = id(repo, known.number);
        let why = format!("The branch has a pull request already: {id}.");
        return Err(Failed::NotSent(why));
    }
    let latest = latest();
    let new = json!({
        "title": title, "body": body, "head": branch, "base": base, "draft": draft,
    });
    let answer = hands
        .send_until(latest, Method::POST, &["repos", owner, name, "pulls"], &new)
        .await
        .map_err(refused)?;
    let opened = answer.body.map(serde_json::from_value::<Opened>);
    match opened {
        Some(Ok(opened)) => Ok(Made::Opened(id(repo, opened.number))),
        _ => Err(unclear()),
    }
}

/// Without a draft, colleagues would be asked to review it, so nothing else is opened.
fn refused(why: Failed) -> Failed {
    match why {
        Failed::Refused(text) if text.to_ascii_lowercase().contains(NO_DRAFTS) => {
            Failed::Refused(NO_DRAFT.into())
        }
        other => other,
    }
}

/// Looks for the deed, and never sends anything. A branch has at most one open pull
/// request into another branch, and there was none right before.
pub(super) async fn find(on: &Reader, deed: &Deed, sent: &Sent) -> Result<Found, Failed> {
    let Deed::Open {
        repo, branch, base, ..
    } = deed
    else {
        return not_yet().await;
    };
    let read = of_branch(on, repo, branch, "all").await?;
    let is_whole = matches!(read, Read::Whole(_));
    // GitHub names no parts of a second.
    let since = sent
        .since
        .and_then(|since| Timestamp::from_second(since.as_second()).ok());
    let is_mine = |pr: &Listed| {
        let by_me = pr.user.as_ref().is_some_and(|by| {
            let id = by.id.to_string();
            id == on.me().id || sent.earlier.contains(&id)
        });
        let is_new = since.is_some_and(|since| pr.created_at >= since);
        by_me && pr.base.r#ref == *base && (pr.state == "open" || is_new)
    };
    let (all, _) = read.split();
    // The team may have closed one and opened the other.
    let mine = all.into_iter().filter(is_mine);
    Ok(match mine.min_by_key(|pr| pr.state != "open") {
        Some(pr) => Found::Made(Made::Opened(id(repo, pr.number))),
        None if is_whole => Found::NotMade(None),
        None => Found::Unclear,
    })
}

/// The pull requests of the branch, the newest first.
async fn of_branch(
    on: &Reader,
    repo: &str,
    branch: &str,
    state: &str,
) -> Result<Read<Vec<Listed>>, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let head = format!("{owner}:{branch}");
    let query = [("head", head.as_str()), ("state", state)];
    let at = ["repos", owner, name, "pulls"];
    // GitHub ignores what it can't read in a question, and gives all of them then.
    let of_it = |mut all: Vec<Listed>| {
        all.retain(|pr| pr.head.r#ref == branch);
        all
    };
    Ok(match on.pages::<Listed>(&at, &query, MOST).await? {
        Read::Whole(all) => Read::Whole(of_it(all)),
        Read::Part(all, missing) => Read::Part(of_it(all), missing),
    })
}

fn id(repo: &str, number: u32) -> PrId {
    PrId {
        repo: repo.into(),
        number,
    }
}

/// What a new pull request of this branch would start with.
pub(in crate::github) async fn plan(
    on: &Reader,
    repo: &str,
    branch: &str,
) -> Result<NewPr, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    check_ref(branch)?;
    let variables = json!({
        "owner": owner,
        "name": name,
        "branch": branch,
        "ref": format!("refs/heads/{branch}"),
    });
    let read = on.ask::<Answer<Repo>>(NEW_PR, variables).await?;
    let read = whole(read, |_| false)?.repository;
    let default = read
        .default_branch_ref
        .ok_or_else(|| Failed::Refused(format!("{repo} has no branch yet.")))?;
    let existing = read.pull_requests.nodes.into_iter().flatten();
    let existing = existing.filter(|pr| !pr.is_cross_repository);
    let target = read.r#ref.and_then(|at| at.target);
    // One of several commits doesn't say what all of them are for.
    let only = default.compare.filter(|compared| compared.ahead_by == 1);
    let only = only.and_then(|only| only.commits.nodes.into_iter().flatten().next());
    let (title, about) = only
        .map(|commit| (commit.message_headline, commit.message_body))
        .unwrap_or_default();
    let templates = read.pull_request_templates.unwrap_or_default();
    let body = template(templates).unwrap_or(about);
    Ok(NewPr {
        head: target.map(|target| Sha(target.oid)),
        base: default.name,
        title: tidy(&title),
        body: clean_draft(&body),
        existing: existing.map(|pr| id(repo, pr.number)).max(),
    })
}

/// `None` if the repo has no template. With several, only the user can choose.
fn template(all: Vec<Template>) -> Option<String> {
    let name = |template: &Template| template.filename.clone().unwrap_or_default();
    let names: Vec<String> = all.iter().map(name).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    match choose_template(&names) {
        TemplateAt::None | TemplateAt::Lost => None,
        TemplateAt::Several => Some(String::new()),
        TemplateAt::Path(chosen) => {
            let at = names.iter().position(|name| *name == chosen)?;
            all.into_iter().nth(at)?.body
        }
    }
}

#[cfg(test)]
mod tests;
