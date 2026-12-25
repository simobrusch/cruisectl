//! The part of the fake GitHub that has pipeline runs.

use std::collections::HashMap;

use reqwest::Url;
use serde_json::{Value, json};

/// The newest runs come first, page by page, and a run started again keeps its
/// place.
#[derive(Default)]
pub(crate) struct Actions {
    /// By the path of their repo, such as `/repos/shop/pay`.
    runs: HashMap<String, Vec<Value>>,
    /// By the ID of their run.
    jobs: HashMap<u64, Vec<Value>>,
    /// By the path of their repo as well.
    workflows: HashMap<String, Vec<Value>>,
}

/// One page, and the address of the next one.
pub(super) type Page = (Value, Option<String>);

impl Actions {
    /// The repo is there, and has nothing yet.
    pub(crate) fn open(&mut self, repo: &str) {
        self.runs.entry(repo.into()).or_default();
        self.workflows.entry(repo.into()).or_default();
    }

    /// Adds the run, or changes it if there is one with its ID. A workflow that the
    /// repo doesn't have yet gets the name of the run.
    pub(crate) fn put(&mut self, repo: &str, run: Value) {
        let mut workflows = self.workflows.get(repo).into_iter().flatten();
        if !workflows.any(|known| known["id"] == run["workflow_id"]) {
            self.put_workflow(
                repo,
                json!({"id": run["workflow_id"], "name": run["name"], "path": run["path"]}),
            );
        }
        let runs = self.runs.entry(repo.into()).or_default();
        match runs.iter_mut().find(|known| known["id"] == run["id"]) {
            Some(known) => *known = run,
            None => runs.push(run),
        }
        runs.sort_by_key(|run| std::cmp::Reverse(run["id"].as_u64()));
    }

    pub(crate) fn put_workflow(&mut self, repo: &str, workflow: Value) {
        self.delete_workflow(repo, &workflow["id"]);
        let workflows = self.workflows.entry(repo.into()).or_default();
        workflows.push(workflow);
    }

    pub(crate) fn delete_workflow(&mut self, repo: &str, id: &Value) {
        let workflows = self.workflows.entry(repo.into()).or_default();
        workflows.retain(|known| known["id"] != *id);
    }

    pub(crate) fn delete(&mut self, repo: &str, run: u64) {
        let runs = self.runs.entry(repo.into()).or_default();
        runs.retain(|known| known["id"] != run);
    }

    pub(crate) fn put_jobs(&mut self, run: u64, jobs: Vec<Value>) {
        self.jobs.insert(run, jobs);
    }

    /// `None` if this is about something else, or there is no such run.
    pub(super) fn read(&self, url: &Url) -> Option<Page> {
        if let Some(repo) = url.path().strip_suffix("/actions/workflows") {
            return Some(page(url, "workflows", self.workflows.get(repo)?));
        }
        let (repo, rest) = url.path().split_once("/actions/runs")?;
        let runs = self.runs.get(repo)?;
        let mut parts = rest.split('/').skip(1);
        let Some(id) = parts.next() else {
            let wanted = asked(url, "status");
            let runs = runs.iter().filter(|run| {
                let has = |name: &str| run[name].as_str() == wanted.as_deref();
                wanted.is_none() || has("status") || has("conclusion")
            });
            return Some(page(
                url,
                "workflow_runs",
                &runs.cloned().collect::<Vec<_>>(),
            ));
        };
        let id: u64 = id.parse().ok()?;
        let run = runs.iter().find(|run| run["id"] == id)?;
        match parts.next() {
            None => Some((run.clone(), None)),
            Some("jobs") => {
                let jobs = self.jobs.get(&id).cloned().unwrap_or_default();
                Some(page(url, "jobs", &jobs))
            }
            Some(_) => None,
        }
    }
}

fn page(url: &Url, name: &str, items: &[Value]) -> Page {
    let number = |name, otherwise| {
        let asked = asked(url, name).and_then(|text| text.parse().ok());
        asked.unwrap_or(otherwise)
    };
    let (size, page) = (number("per_page", 30), number("page", 1));
    let start = (size * (page - 1)).min(items.len());
    let end = (start + size).min(items.len());
    let next = (end < items.len()).then(|| {
        let mut others: Vec<_> = url.query_pairs().into_owned().collect();
        others.retain(|(name, _)| name != "page");
        let mut next = url.clone();
        let mut query = next.query_pairs_mut();
        query.clear().extend_pairs(others);
        query.append_pair("page", &(page + 1).to_string());
        drop(query);
        next.to_string()
    });
    let body = json!({"total_count": items.len(), name: items[start..end]});
    (body, next)
}

fn asked(url: &Url, name: &str) -> Option<String> {
    let mut pairs = url.query_pairs();
    pairs.find_map(|(known, value)| (known == name).then(|| value.into_owned()))
}
