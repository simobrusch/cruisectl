//! Reads one list, or single stories.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::client::{Client, NotRead, Question};
use super::cursor::{End, Listed, issues};
use super::lists::{Mode, Source};
use super::wire::{issue_id, list};
use crate::domain::IssueId;
use crate::ports::PortError;

/// More than Jira gives with our fields. It decides itself how many fit.
const STORIES_PER_PAGE: &str = "1000";
const IDS_PER_PAGE: &str = "5000";
/// How many stories Jira lets us name in one request.
pub(super) const MOST_NAMED: usize = 50;
/// How many single stories Jira tells about in one request.
pub(super) const BATCH: usize = 100;

/// Everything that is needed to read a list.
pub(super) struct Job {
    /// The number of the list.
    pub at: usize,
    pub mode: Mode,
    pub path: String,
    pub fields: String,
    /// The stories that must be told as they are now, although lists lag behind.
    pub named: Vec<IssueId>,
}

pub(super) fn path(board: u64, source: Source) -> String {
    let base = format!("/rest/software/1.0/board/{board}");
    match source {
        Source::Sprint(id) => format!("{base}/sprint/{id}/issue"),
        Source::Backlog => format!("{base}/backlog"),
        Source::Board | Source::BesideBacklog => format!("{base}/issue"),
    }
}

/// Reads a list, several times if there are too many names for one request. An
/// error means that nothing else has to be asked.
pub(super) async fn read(client: &Client, job: &Job) -> Result<Listed, PortError> {
    let first = job.named.chunks(MOST_NAMED).next().unwrap_or_default();
    let mut all = read_once(client, job, first).await?;
    for start in (0..job.named.len()).step_by(MOST_NAMED).skip(1) {
        if matches!(all.end, End::Failed(_)) {
            break;
        }
        let (earlier, rest) = job.named.split_at(start);
        let named = &rest[..rest.len().min(MOST_NAMED)];
        let Listed { items, end } = read_once(client, job, named).await?;
        all.items = corrected(all.items, items, named, earlier);
        if !matches!(end, End::Complete) {
            all.end = end;
        }
    }
    Ok(all)
}

async fn read_once(client: &Client, job: &Job, named: &[IssueId]) -> Result<Listed, PortError> {
    read_until(client, job, named, |_| false).await
}

/// Reads a list page by page. `is_enough` gets each page and can end that.
pub(super) async fn read_until(
    client: &Client,
    job: &Job,
    named: &[IssueId],
    is_enough: impl FnMut(&[Value]) -> bool,
) -> Result<Listed, PortError> {
    let mut query = match job.mode {
        Mode::Ids => vec![("fields", "id"), ("maxResults", IDS_PER_PAGE)],
        Mode::Full | Mode::Changed(_) => vec![
            ("fields", job.fields.as_str()),
            ("maxResults", STORIES_PER_PAGE),
        ],
    };
    let jql;
    if let Mode::Changed(minutes) = job.mode {
        // Counted back from now, so no time zone matters.
        jql = format!("updated >= \"-{minutes}m\"");
        query.push(("jql", &jql));
    }
    query.extend(named.iter().map(|id| ("reconcileIssues", id.0.as_str())));
    issues(client, &job.path, &query, is_enough).await
}

/// Reads which of these stories are in a list, at most [`MOST_NAMED`]. Jira
/// refuses that if one of them is gone.
pub(super) async fn read_only(
    client: &Client,
    path: &str,
    ids: &[IssueId],
    is_enough: impl FnMut(&[Value]) -> bool,
) -> Result<Listed, PortError> {
    let ids: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    let jql = format!("id in ({})", ids.join(", "));
    let mut query = vec![
        ("fields", "id"),
        ("maxResults", STORIES_PER_PAGE),
        ("jql", &jql),
    ];
    query.extend(ids.iter().map(|id| ("reconcileIssues", *id)));
    issues(client, path, &query, is_enough).await
}

/// The list with the named stories as `newer` has them, each behind the same
/// story as there. The stories that were named earlier can be missing in
/// `newer`, so those in between go first.
fn corrected(
    mut list: Vec<Value>,
    newer: Vec<Value>,
    named: &[IssueId],
    earlier: &[IssueId],
) -> Vec<Value> {
    let ids = |list: &[Value]| list.iter().filter_map(issue_id).collect::<HashSet<_>>();
    let is_in = |ids: &[IssueId], item: &Value| issue_id(item).is_some_and(|x| ids.contains(&x));
    list.retain(|item| !is_in(named, item));
    let (there, newer_ids) = (ids(&list), ids(&newer));
    let mut before = None;
    for item in newer {
        let id = issue_id(&item);
        if is_in(named, &item) {
            let same = list.iter().position(|other| before == issue_id(other));
            let start = before.as_ref().and(same).map_or(0, |at| at + 1);
            let is_between = |other: &&Value| {
                let is_missing = issue_id(other).is_some_and(|id| !newer_ids.contains(&id));
                is_missing && is_in(earlier, other)
            };
            let between = list[start..].iter().take_while(is_between).count();
            list.insert(start + between, item);
        } else if !id.as_ref().is_some_and(|id| there.contains(id)) {
            continue;
        }
        before = id;
    }
    list
}

/// What Jira told about single stories.
pub(super) struct Batch {
    pub items: Vec<Value>,
    /// Whether stories are missing because something went wrong.
    pub has_errors: bool,
}

/// Reads up to [`BATCH`] stories by their IDs. Those that are gone are left out.
pub(super) async fn read_batch(
    client: &Client,
    ids: &[IssueId],
    fields: &str,
) -> Result<Batch, NotRead> {
    let ids: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    let fields: Vec<&str> = fields.split(',').collect();
    let body = json!({ "issueIdsOrKeys": ids, "fields": fields });
    let mut answer: Value = client.read_by_post(Question::STORIES, &body).await?;
    let errors = answer["issueErrors"].as_array();
    let has_errors = errors.is_some_and(|errors| !errors.is_empty());
    let items = list(&mut answer, "/issues")?;
    Ok(Batch { items, has_errors })
}
