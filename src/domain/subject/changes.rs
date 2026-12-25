//! The changed files of a pull request.

use serde::{Deserialize, Serialize};

use crate::domain::{Hunk, Sha};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    /// The commit that the changes lead to. Notes on lines are about this one.
    pub head: Sha,
    pub files: Vec<FileChange>,
    /// Whether there are more files than GitHub tells.
    pub is_cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// Only if it was renamed or copied.
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    pub added: u32,
    pub removed: u32,
    pub body: ChangeBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
    Renamed,
    Copied,
    /// Such as only another mode, or something new to cruisectl.
    Other,
}

/// The changed lines, or why there are none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeBody {
    /// None if the file is empty.
    Rows(Vec<Hunk>),
    OnlyRenamed,
    TooLarge,
    Binary,
    /// GitHub sent none and doesn't say why.
    NoPatch,
    /// GitHub sent some that make no sense to us.
    Unreadable,
}
