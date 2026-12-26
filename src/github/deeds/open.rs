//! Opens a pull request, and describes it.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::now::{Answer, latest, unclear, whole};
use crate::clean::clean_draft;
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
/// The template that GitHub takes if nobody chooses one, without its ending.
const USUAL_TEMPLATE: &str = "pull_request_template";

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

impl Template {
    fn is_usual(&self) -> bool {
        let name = self.filename.as_deref().unwrap_or_default();
        let name = name.rsplit('/').next().unwrap_or(name).to_lowercase();
        name.split('.').next() == Some(USUAL_TEMPLATE)
    }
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
        .await?;
    let opened = answer.body.map(serde_json::from_value::<Opened>);
    match opened {
        Some(Ok(opened)) => Ok(Made::Opened(id(repo, opened.number))),
        _ => Err(unclear()),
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
    Ok(match all.into_iter().find(is_mine) {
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
fn template(mut all: Vec<Template>) -> Option<String> {
    let at = all.iter().position(Template::is_usual);
    let one = match (at, all.len()) {
        (_, 0) => return None,
        (Some(at), _) => all.swap_remove(at),
        (None, 1) => all.swap_remove(0),
        (None, _) => return Some(String::new()),
    };
    one.body
}

#[cfg(test)]
mod tests;
