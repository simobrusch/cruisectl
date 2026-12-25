//! What a branch asks for before something is merged into it.

use serde::Deserialize;
use serde_json::{Value, json};

use super::cloud::not_yet;
use super::error::{Failed, NOT_IN_PLAN, unreadable};
use super::found::{Found, Missing};
use super::prs::Answer;
use super::reader::Reader;
use crate::domain::{MergePlan, PrId, Required, Rule};

/// Of all rulesets together.
const MOST_RULES: usize = 500;

/// These rules say who may change a branch and what its commits look like. None of
/// them waits for something to run.
const ABOUT_NO_CHECK: [&str; 17] = [
    "branch_name_pattern",
    "commit_author_email_pattern",
    "commit_message_pattern",
    "committer_email_pattern",
    "copilot_code_review",
    "creation",
    "deletion",
    "file_extension_restriction",
    "file_path_restriction",
    "lock_branch",
    "max_file_path_length",
    "max_file_size",
    "merge_queue",
    "non_fast_forward",
    "required_linear_history",
    "tag_name_pattern",
    "update",
];

/// Both kinds of rules: newer rulesets and the older protection of a branch. The
/// newer ones can all be read. Of the older ones, GitHub only shows what concerns the
/// user, and doesn't say which app has to report a check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Rules {
    pub required: Vec<Required>,
    /// What it wants beside the checks.
    pub demands: Vec<Rule>,
    /// Whether it also asks for something that can't be compared with the checks, such
    /// as a workflow of another repo, or for something that cruisectl doesn't know.
    pub has_others: bool,
}

const PROTECTION: &str = "query Protection($owner: String!, $name: String!, $branch: String!) {
  repository(owner: $owner, name: $name) {
    ref(qualifiedName: $branch) { refUpdateRule {
      requiredStatusCheckContexts requiresCodeOwnerReviews
      requiresConversationResolution requiresSignatures
    } }
  }
}";

#[derive(Debug, Deserialize)]
struct WithBranch {
    #[serde(rename = "ref")]
    branch: Option<Branch>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Branch {
    ref_update_rule: Option<Protection>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separate facts, as GitHub gives them"
)]
struct Protection {
    required_status_check_contexts: Option<Vec<Option<String>>>,
    requires_code_owner_reviews: bool,
    requires_conversation_resolution: bool,
    requires_signatures: bool,
}

/// A rule of a ruleset. What it wants depends on its kind.
#[derive(Clone, Debug, Deserialize)]
struct Raw {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OfReviews {
    require_code_owner_review: bool,
    require_last_push_approval: bool,
    required_review_thread_resolution: bool,
}

#[derive(Deserialize)]
struct OfChecks {
    required_status_checks: Vec<OfCheck>,
}

#[derive(Deserialize)]
struct OfCheck {
    context: String,
    integration_id: Option<i64>,
}

impl Rules {
    fn wants(&mut self, name: String, app: Option<u64>) {
        let required = Required { name, app };
        if !self.required.contains(&required) {
            self.required.push(required);
        }
    }

    fn has(&mut self, rule: Rule, applies: bool) {
        if applies && !self.demands.contains(&rule) {
            self.demands.push(rule);
        }
    }

    fn add(&mut self, raw: Raw) -> Result<(), Failed> {
        match raw.kind.as_str() {
            "required_status_checks" => {
                let of: OfChecks = parameters(raw)?;
                for check in of.required_status_checks {
                    // Any app will do without one, and GitHub also has -1 for that.
                    let app = check.integration_id.and_then(|id| u64::try_from(id).ok());
                    self.wants(check.context, app.filter(|id| *id > 0));
                }
            }
            "pull_request" => {
                let of: OfReviews = parameters(raw)?;
                self.has(Rule::CodeOwnerReview, of.require_code_owner_review);
                self.has(Rule::LastPushApproval, of.require_last_push_approval);
                self.has(Rule::ResolvedThreads, of.required_review_thread_resolution);
            }
            "required_signatures" => self.has(Rule::SignedCommits, true),
            kind if ABOUT_NO_CHECK.contains(&kind) => {}
            // Such as `workflows` or `code_scanning`, and whatever GitHub adds later.
            _ => self.has_others = true,
        }
        Ok(())
    }

    fn add_protection(&mut self, old: Protection) {
        let names = old.required_status_check_contexts.into_iter().flatten();
        for name in names.flatten() {
            self.wants(name, None);
        }
        self.has(Rule::CodeOwnerReview, old.requires_code_owner_reviews);
        self.has(Rule::ResolvedThreads, old.requires_conversation_resolution);
        self.has(Rule::SignedCommits, old.requires_signatures);
    }
}

fn parameters<T: serde::de::DeserializeOwned>(raw: Raw) -> Result<T, Failed> {
    serde_json::from_value(raw.parameters).map_err(|_| unreadable())
}

/// If one of the two kinds can't be read, nobody knows what is asked for.
pub(super) async fn read(on: &Reader, repo: &str, branch: &str) -> Result<Rules, Failed> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let mut rules = Rules::default();
    let parts = ["repos", owner, name, "rules", "branches", branch];
    match on.pages::<Raw>(&parts, &[], MOST_RULES).await {
        Ok(Found::Whole(all)) => {
            for raw in all {
                rules.add(raw)?;
            }
        }
        Ok(Found::Part(..)) => return Err(unreadable()),
        Err(Failed::Refused(words)) if words.starts_with(NOT_IN_PLAN) => {}
        Err(error) => return Err(error),
    }
    let branch = format!("refs/heads/{branch}");
    let variables = json!({"owner": owner, "name": name, "branch": branch});
    let found = on.ask::<Answer<WithBranch>>(PROTECTION, variables).await?;
    let (answer, missing) = found.split();
    if let Some(Missing::Denied(denied)) = missing {
        let why = denied.into_iter().next().map(|denied| denied.why);
        return Err(why.unwrap_or_else(unreadable));
    }
    let old = answer.repository.branch.and_then(|x| x.ref_update_rule);
    if let Some(old) = old {
        rules.add_protection(old);
    }
    Ok(rules)
}

pub(super) async fn plan(_: &Reader, _: &PrId) -> Result<MergePlan, Failed> {
    not_yet().await
}
