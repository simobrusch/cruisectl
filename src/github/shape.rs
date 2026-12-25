//! What the log may say about an address.

use reqwest::Url;

/// These say nothing about the user. Everything else is hidden, also in addresses
/// that nobody has thought of here.
const WORDS: &[&str] = &[
    "actions",
    "annotations",
    "approvals",
    "approve",
    "artifacts",
    "assignees",
    "attempts",
    "branches",
    "cancel",
    "check-runs",
    "check-suites",
    "collaborators",
    "comments",
    "commits",
    "compare",
    "contents",
    "deployments",
    "environments",
    "events",
    "files",
    "git",
    "graphql",
    "issues",
    "jobs",
    "labels",
    "logs",
    "members",
    "memberships",
    "merge",
    "merge-async",
    "notifications",
    "orgs",
    "pending_deployments",
    "permission",
    "protection",
    "pulls",
    "rate_limit",
    "repos",
    "repositories",
    "requested_reviewers",
    "rerun",
    "rerun-failed-jobs",
    "reviews",
    "rules",
    "rulesets",
    "runs",
    "search",
    "status",
    "statuses",
    "steps",
    "subscription",
    "teams",
    "threads",
    "update-branch",
    "user",
    "users",
    "workflows",
];

/// The path without numbers and names. A name can also look like one of the words,
/// so what follows some of them is hidden in any case.
pub(super) fn shape(url: &Url) -> String {
    let mut parts = Vec::new();
    let mut names = 0;
    for part in url.path_segments().into_iter().flatten() {
        let is_name = names > 0 || !WORDS.contains(&part);
        parts.push(if is_name { "*" } else { part });
        names = match part {
            _ if names > 0 => names - 1,
            "repos" => 2,
            "orgs" | "users" | "teams" | "members" | "memberships" | "collaborators"
            | "assignees" | "labels" | "environments" | "branches" | "commits" | "statuses"
            | "workflows" => 1,
            // From here on, it's the path of a file or a branch.
            "contents" | "compare" | "git" => usize::MAX,
            _ => 0,
        };
    }
    format!("/{}", parts.join("/"))
}
