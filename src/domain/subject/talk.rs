//! What was said about a pull request.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::{Answered, FilePlace, Person, RemarkId, RemarkKind, Row, settles};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// Oldest first.
    pub threads: Vec<Thread>,
    /// Whether the user began a review on GitHub and didn't send it. Until then,
    /// GitHub refuses other reviews and replies.
    pub has_pending_review: bool,
    /// Whether there is more than we read.
    pub is_cut: bool,
}

/// GitHub's ID of a thread. A comment that can't be answered in a thread has its
/// own ID here.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ThreadId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    pub id: ThreadId,
    pub kind: ThreadKind,
    /// If it is outdated, the place that it had once.
    pub place: Option<FilePlace>,
    /// The lines that it was about.
    pub lines: Vec<Row>,
    pub is_resolved: bool,
    /// Whether the lines have changed since.
    pub is_outdated: bool,
    pub can: ThreadRights,
    /// Never empty, oldest first. A reply goes to the first one.
    pub remarks: Vec<Remark>,
}

/// What the login may do there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadRights {
    pub reply: bool,
    pub resolve: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadKind {
    Lines,
    /// A comment below the pull request.
    Conversation,
    /// The text of a review.
    Review,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remark {
    pub id: RemarkId,
    pub author: Person,
    pub from_ai: bool,
    pub kind: RemarkKind,
    pub at: Timestamp,
    /// As it was written, in Markdown.
    pub text: String,
    /// What the user said about it here, or that the thread is resolved.
    pub answer: Option<Answered>,
}

impl Remark {
    /// Whether nothing is left to do about it. An answer alone may not be enough.
    pub fn is_settled(&self) -> bool {
        let answer = self.answer.as_ref();
        answer.is_some_and(|answer| settles(self.kind, answer))
    }
}
