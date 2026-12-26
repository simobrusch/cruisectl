//! What a pull request of an agent has to know about its repository.

use serde::Deserialize;
use serde_json::json;

use super::now::{Answer, whole};
use crate::github::error::Failed;
use crate::github::reader::Reader;
use crate::github::workflows::owner_and_name;
use crate::ports::{AboutRepo, NamedTemplate};

/// The templates can come from the owner's repository `.github`, which has no other way here.
const ABOUT: &str = "query AboutRepo($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    visibility
    defaultBranchRef { name }
    pullRequests(states: MERGED, first: 10, orderBy: {field: CREATED_AT, direction: DESC}) {
      nodes { title }
    }
    pullRequestTemplates { filename body }
  }
}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    visibility: Option<String>,
    default_branch_ref: Option<Named>,
    pull_requests: Titles,
    pull_request_templates: Option<Vec<Template>>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Titles {
    nodes: Vec<Option<Titled>>,
}

#[derive(Deserialize)]
struct Titled {
    title: String,
}

#[derive(Deserialize)]
struct Template {
    filename: Option<String>,
    body: Option<String>,
}

pub(in crate::github) async fn read(on: &Reader, repo: &str) -> Result<AboutRepo, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let variables = json!({"owner": owner, "name": name});
    let read = on.ask::<Answer<Repo>>(ABOUT, variables).await?;
    let read = whole(read, |_| false)?.repository;
    let base = read
        .default_branch_ref
        .ok_or_else(|| Failed::Refused(format!("{repo} has no branch yet.")))?;
    let is_public = match read.visibility.as_deref() {
        Some("PUBLIC") => Some(true),
        Some("PRIVATE" | "INTERNAL") => Some(false),
        _ => None,
    };
    let titles = read.pull_requests.nodes.into_iter().flatten();
    let templates = read.pull_request_templates.unwrap_or_default();
    Ok(AboutRepo {
        me: on.me().clone(),
        is_public,
        base: base.name,
        titles: titles.map(|titled| titled.title).collect(),
        templates: templates
            .into_iter()
            .map(|template| NamedTemplate {
                name: template.filename.unwrap_or_default(),
                text: template.body,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests;
