//! Stories of the board and the comments on them.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The Jira key, such as `PAY-129`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StoryKey(pub String);

impl fmt::Display for StoryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub key: StoryKey,
    pub title: String,
    pub kind: String,
    pub column: String,
    pub assignee: Option<Person>,
    pub points: Option<f32>,
    pub sprint: Option<u64>,
    pub rank: u32,
    pub description: String,
    pub criteria: Vec<String>,
    pub comments: Vec<Comment>,
    pub readiness: Readiness,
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
