//! What a merge would do, and what stops it.

use serde::Deserialize;
use serde_json::{Value, json};

use super::error::Failed;
use super::now::{self, Now};
use super::reader::Reader;
use super::repos::Watched;
use super::rules::{METHODS, Rules};
use super::workflows::{owner_and_name, whole};
use crate::clean::{clean, clean_draft};
use crate::domain::{MergeMethod, MergePlan, MergeWay, PrId, Sha};

/// GitHub makes the texts from the settings of the repo.
const MERGE_PLAN: &str = "query MergePlan($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed viewerDefaultMergeMethod
    deleteBranchOnMerge
    pullRequest(number: $number) {
      headRefOid baseRefName isMergeQueueEnabled stack { number }
      mergeTitle: viewerMergeHeadlineText(mergeType: MERGE)
      mergeBody: viewerMergeBodyText(mergeType: MERGE)
      squashTitle: viewerMergeHeadlineText(mergeType: SQUASH)
      squashBody: viewerMergeBodyText(mergeType: SQUASH)
    }
  }
}";

/// The ways that the settings of a repo allow.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Ways {
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
    rebase_merge_allowed: bool,
}

impl Ways {
    pub fn has(&self, method: MergeMethod) -> bool {
        match method {
            MergeMethod::Merge => self.merge_commit_allowed,
            MergeMethod::Squash => self.squash_merge_allowed,
            MergeMethod::Rebase => self.rebase_merge_allowed,
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    repository: Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    #[serde(flatten)]
    allowed: Ways,
    /// The one that the user took last here, or else the one of the repo.
    viewer_default_merge_method: String,
    delete_branch_on_merge: bool,
    pull_request: Proposal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proposal {
    head_ref_oid: String,
    base_ref_name: String,
    is_merge_queue_enabled: bool,
    stack: Option<Value>,
    merge_title: String,
    merge_body: String,
    squash_title: String,
    squash_body: String,
}

impl Repo {
    /// All that the repo and the branch allow, the favorite first.
    fn ways(&self, rules: Option<&Rules>) -> Vec<MergeWay> {
        let refused = rules.map_or(&[][..], |rules| &rules.refused_methods);
        let is_allowed = |method| self.allowed.has(method) && !refused.contains(&method);
        let favorite = self.viewer_default_merge_method.to_lowercase();
        let mut allowed = METHODS.to_vec();
        allowed.retain(|(method, _)| is_allowed(*method));
        allowed.sort_by_key(|(_, name)| *name != favorite);
        let pr = &self.pull_request;
        let way = |(method, _)| {
            let (title, body) = match method {
                MergeMethod::Merge => (&*pr.merge_title, &*pr.merge_body),
                MergeMethod::Squash => (&*pr.squash_title, &*pr.squash_body),
                MergeMethod::Rebase => ("", ""),
            };
            MergeWay {
                method,
                title: clean(title),
                body: clean_draft(body),
            }
        };
        allowed.into_iter().map(way).collect()
    }
}

pub(super) async fn read(on: &Reader, watched: &Watched, id: &PrId) -> Result<MergePlan, Failed> {
    let (owner, name) = owner_and_name(&id.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": id.number});
    let repo = whole(on.ask::<Answer>(MERGE_PLAN, variables).await?)?.repository;
    let proposal = &repo.pull_request;
    let now = now::read(on, watched, id).await?;
    let Now { pr, rules, .. } = now.ok_or(Failed::NotFound)?;
    if pr.head.0 != proposal.head_ref_oid || pr.base != proposal.base_ref_name {
        return Err(now::moved());
    }
    Ok(MergePlan {
        head: Sha(proposal.head_ref_oid.clone()),
        base: pr.base,
        merge: pr.merge,
        clean: pr.clean,
        remarks: pr.remarks,
        ways: repo.ways(rules.as_ref()),
        has_queue: proposal.is_merge_queue_enabled,
        is_stacked: proposal.stack.is_some(),
        deletes_branch: repo.delete_branch_on_merge,
    })
}

#[cfg(test)]
mod tests;
