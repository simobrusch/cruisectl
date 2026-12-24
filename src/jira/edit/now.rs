//! What a story has in Jira right now.

use serde_json::{Value, json};

use super::super::client::NotRead;
use super::super::wire::{issue_id, number, text, unexpected};
use super::super::writer::Writer;
use crate::domain::{ESTIMATE, HistoryMark, IssueId, StoryKey, StoryValues, TEXT, TITLE};
use crate::ports::PortError;

/// The fields that can be edited, but for the estimate.
const FIELDS: &str = "summary,description,labels,parent,priority,assignee";
const MORE: &str = "issuetype,project";

pub(super) struct Now {
    pub id: IssueId,
    pub key: Option<String>,
    pub values: StoryValues,
    /// As Jira sent them, with names.
    pub raw: Value,
    pub history: History,
}

/// The newest entries of the changelog.
pub(super) struct History {
    pub entries: Vec<Value>,
    /// How many there are in all. `None` if Jira doesn't tell.
    total: Option<u64>,
}

impl History {
    fn new(issue: &Value) -> Self {
        let log = &issue["changelog"];
        Self {
            entries: log["histories"].as_array().cloned().unwrap_or_default(),
            total: number(&log["total"]),
        }
    }

    /// `None` if Jira doesn't tell enough to find what comes later.
    pub fn mark(&self) -> Option<HistoryMark> {
        let ids = self.entries.iter().map(|entry| number(&entry["id"]));
        let ids: Option<Vec<u64>> = ids.collect();
        Some(HistoryMark {
            newest: ids?.into_iter().max().unwrap_or(0),
            total: self.total?,
        })
    }

    /// The entries since then, the oldest first. `None` if some are missing.
    pub fn since(&self, mark: &HistoryMark) -> Option<Vec<&Value>> {
        let id = |entry: &Value| number(&entry["id"]).unwrap_or(0);
        let new = self.entries.iter().filter(|x| id(x) > mark.newest);
        let mut new: Vec<&Value> = new.collect();
        new.sort_by_key(|entry| id(entry));
        let added = self.total?.checked_sub(mark.total)?;
        (added == new.len() as u64).then_some(new)
    }
}

impl Now {
    /// `estimate` is the ID of the field with the points.
    pub fn new(issue: &Value, estimate: Option<&str>) -> Result<Self, PortError> {
        let raw = &issue["fields"];
        let id = issue_id(issue).filter(|_| raw.is_object());
        Ok(Self {
            id: id.ok_or_else(unexpected)?,
            key: text(&issue["key"]),
            values: values(raw, estimate),
            raw: raw.clone(),
            history: History::new(issue),
        })
    }
}

/// The values of all fields in the form that the user edits.
pub(super) fn values(raw: &Value, estimate: Option<&str>) -> StoryValues {
    let part = |field: &str, name: &str| {
        let value = text(&raw[field][name]);
        value.map_or(Value::Null, |value| json!({ name: value }))
    };
    let labels = raw["labels"].as_array().cloned().unwrap_or_default();
    let mut values = StoryValues::from([
        (TITLE.into(), json!(text(&raw[TITLE]).unwrap_or_default())),
        (TEXT.into(), raw[TEXT].clone()),
        ("labels".into(), json!(labels)),
        ("parent".into(), part("parent", "key")),
        ("priority".into(), part("priority", "id")),
        ("assignee".into(), part("assignee", "accountId")),
    ]);
    if let Some(field) = estimate {
        let points = raw[field]
            .as_f64()
            .map_or(Value::Null, |points| json!(points));
        values.insert(ESTIMATE.into(), points);
    }
    values
}

impl Writer<'_> {
    pub(super) async fn now_of(
        &self,
        key: &StoryKey,
        path: &str,
        estimate: Option<&str>,
    ) -> Result<Now, PortError> {
        let fields: Vec<&str> = [FIELDS, MORE].into_iter().chain(estimate).collect();
        let fields = fields.join(",");
        let query = [("fields", fields.as_str()), ("expand", "changelog")];
        let issue = self.client.read::<Value>(path, &query).await;
        Now::new(&issue.map_err(|failure| gone(key, failure))?, estimate)
    }
}

pub(super) fn gone(key: &StoryKey, failure: NotRead) -> PortError {
    match (failure.status, failure.error) {
        (Some(404), PortError::Refused(_)) => is_gone(key),
        (_, error) => error,
    }
}

pub(super) fn is_gone(key: &StoryKey) -> PortError {
    PortError::Refused(format!(
        "{key} isn't in Jira any more, or you may not see it now."
    ))
}
