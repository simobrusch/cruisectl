//! Stories of the board and the comments on them.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::StoryMark;

/// Jira's own ID of a story. It stays when the story gets another key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IssueId(pub String);

impl fmt::Display for IssueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The Jira key, such as `PAY-129`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StoryKey(pub String);

impl StoryKey {
    pub fn project(&self) -> Option<&str> {
        self.0.rsplit_once('-').map(|(project, _)| project)
    }
}

impl fmt::Display for StoryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Jira's ID of a status. Two statuses can have the same name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StatusId(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub id: StatusId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub id: IssueId,
    pub key: StoryKey,
    pub title: String,
    pub kind: String,
    pub status: Status,
    pub epic: Option<StoryKey>,
    /// The story that this is a sub-task of. Jira keeps both in one list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_task_of: Option<StoryKey>,
    pub assignee: Option<Person>,
    pub points: Option<f32>,
    pub sprint: Option<u64>,
    pub rank: u32,
    pub description: String,
    pub criteria: Vec<String>,
    pub comments: Vec<Comment>,
    pub readiness: Readiness,
    /// When something in it changed for the last time, if its source tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<Timestamp>,
    /// What somebody has found out about whether it can be started. Only a snapshot has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Box<StoryMark>>,
}

/// Whether a story can be started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Readiness {
    Unknown,
    Ready,
    Unclear(String),
    TooBig(String),
}

/// A comment on a story or a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub author: Person,
    pub from_ai: bool,
    pub at: Timestamp,
    pub text: String,
    pub place: Option<String>,
    pub resolved: bool,
}
