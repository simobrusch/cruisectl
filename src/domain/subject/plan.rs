//! What GitHub proposes before a merge, and before a pull request is opened.

use serde::{Deserialize, Serialize};

use crate::domain::{Cleanliness, MergeState, PrId, RemarkHead, Sha};

/// All of it is about `head`. If the pull request has another one by now, look
/// again before you merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergePlan {
    pub head: Sha,
    pub base: String,
    pub merge: MergeState,
    pub clean: Cleanliness,
    /// What was read of the remarks for it, `None` if they couldn't be read.
    pub remarks: Option<Vec<RemarkHead>>,
    /// Only what the repo allows, its favorite first.
    pub ways: Vec<MergeWay>,
    /// Whether it goes into a queue, which decides about the method and the
    /// texts itself.
    pub has_queue: bool,
    /// Whether a merge would take other pull requests along.
    pub is_stacked: bool,
    /// Whether GitHub deletes the branch on its own after the merge.
    pub deletes_branch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeWay {
    pub method: MergeMethod,
    /// Empty for a rebase, which has no commit of its own.
    pub title: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPr {
    /// The newest commit of the branch on GitHub. `None` if it isn't pushed.
    pub head: Option<Sha>,
    pub base: String,
    pub title: String,
    /// From the template of the repo, if it has one.
    pub body: String,
    /// The open pull request that the branch already has.
    pub existing: Option<PrId>,
}
