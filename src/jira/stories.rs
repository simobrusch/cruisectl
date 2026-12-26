//! Turns what Jira tells about a story into ours.

use serde::Deserialize;
use serde_json::Value;

use super::wire::{self, issue_id, text};
use crate::domain::{Person, Readiness, Status, StatusId, Story, StoryKey};

const FIELDS: &str = "summary,issuetype,status,assignee,parent,updated";

/// The fields to ask for. `estimate` is the one that the board uses.
pub(super) fn fields(estimate: Option<&str>) -> String {
    let estimate = estimate.map(|field| format!(",{field}"));
    format!("{FIELDS}{}", estimate.unwrap_or_default())
}

/// The story, without its sprint and rank: only the lists know these. `None`
/// if it has no usable ID; anything else may be missing.
pub(super) fn story(issue: &Value, estimate: Option<&str>) -> Option<Story> {
    let id = issue_id(issue)?;
    let fields = &issue["fields"];
    let or_unknown = |value: &Value| text(value).unwrap_or_else(|| "Unknown".into());
    let (epic, sub_task_of) = parents(fields);
    Some(Story {
        key: key(issue).unwrap_or_else(|| StoryKey(id.0.clone())),
        id,
        title: text(&fields["summary"]).unwrap_or_else(|| "(no title)".into()),
        kind: or_unknown(&fields["issuetype"]["name"]),
        status: Status {
            id: StatusId(text(&fields["status"]["id"]).unwrap_or_default()),
            name: or_unknown(&fields["status"]["name"]),
        },
        epic,
        sub_task_of,
        assignee: fields["assignee"].is_object().then(|| Person {
            id: text(&fields["assignee"]["accountId"]).unwrap_or_default(),
            name: or_unknown(&fields["assignee"]["displayName"]),
        }),
        points: estimate.and_then(|field| points(&fields[field])),
        sprint: None,
        rank: 0,
        // These are only read for a story that is opened.
        description: String::new(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
        updated: wire::time(&fields["updated"]),
        mark: None,
    })
}

pub(super) fn key(issue: &Value) -> Option<StoryKey> {
    text(&issue["key"]).map(StoryKey)
}

/// Whether this is an epic, or something above epics.
pub(super) fn is_epic(issue: &Value) -> bool {
    let level = &issue["fields"]["issuetype"]["hierarchyLevel"];
    level.as_i64().is_some_and(|level| level > 0)
}

/// The epic, and the story that this is a sub-task of. Jira has one field for
/// both.
fn parents(fields: &Value) -> (Option<StoryKey>, Option<StoryKey>) {
    let level = |of: &Value| of["issuetype"]["hierarchyLevel"].as_i64();
    let parent = &fields["parent"];
    let parent_level = level(&parent["fields"]);
    let is_sub_task = fields["issuetype"]["subtask"] == true
        || level(fields).is_some_and(|level| level < 0)
        || parent_level == Some(0);
    if is_sub_task {
        let parent = key(parent).unwrap_or_else(|| StoryKey("Unknown".into()));
        return (None, Some(parent));
    }
    let is_epic = parent_level.is_none_or(|level| level == 1);
    (key(parent).filter(|_| is_epic), None)
}

fn points(value: &Value) -> Option<f32> {
    let points = f32::deserialize(value).ok();
    points.filter(|points| points.is_finite() && *points >= 0.0)
}
