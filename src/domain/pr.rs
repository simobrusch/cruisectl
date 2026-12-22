//! Pull requests and their reviews.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Comment, Person, StoryKey};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PrId {
    pub repo: String,
    pub number: u32,
}

impl fmt::Display for PrId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.number)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub id: PrId,
    pub story: Option<StoryKey>,
    pub title: String,
    pub branch: String,
    pub author: Person,
    pub draft: bool,
    pub merged: bool,
    pub reviewers: Vec<Review>,
    pub comments: Vec<Comment>,
    pub files: Vec<FileChange>,
    pub updated: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub person: Person,
    pub verdict: Verdict,
    pub asked: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    Waiting,
    Approved,
    ChangesRequested,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub patch: String,
}
