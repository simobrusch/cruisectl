//! Pull requests and their reviews.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{
    Check, Cleanliness, FilePlace, Flaw, MergeBlock, MergeState, Person, RemarkId, RemarkKind,
    Repeat, ResolvedThread, Sha, StoryKey, ThreadId,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PrId {
    /// With its owner, such as `shop/pay`.
    pub repo: String,
    pub number: u32,
}

impl fmt::Display for PrId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.number)
    }
}

/// What the lists and marks need. The changes and the texts of the remarks can
/// be long, so they are a [`Subject`](super::Subject) of their own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub id: PrId,
    /// Its page on GitHub.
    pub url: String,
    /// The engine decides which one it is.
    pub story: Option<StoryKey>,
    /// Why it belongs to `story`.
    pub link: Link,
    /// Other stories that it names.
    pub also: Vec<StoryKey>,
    pub title: String,
    pub branch: String,
    /// The newest commit. All that is said about checks and merging is about
    /// this one.
    pub head: Sha,
    /// The branch that it goes into.
    pub base: String,
    pub author: Person,
    pub draft: bool,
    pub state: PrState,
    pub reviewers: Vec<Review>,
    /// Older attempts may be among them; see [`newest`](super::newest).
    pub checks: Vec<Check>,
    pub clean: Cleanliness,
    /// Whether GitHub would merge it, which says nothing about `clean`.
    pub merge: MergeState,
    /// `None` if nobody has read them.
    pub remarks: Option<Vec<RemarkHead>>,
    /// How many threads nobody has resolved. This is known before `remarks`, and
    /// `None` if not even that was read.
    pub open_threads: Option<u32>,
    /// The threads that are resolved on GitHub, as far as they were read.
    #[serde(default)]
    pub resolved: Vec<ResolvedThread>,
    /// Which remarks of an AI say what it has said before. Only the engine needs them, and
    /// it takes them out before it shows the pull request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<Repeat>,
    pub updated: Timestamp,
}

impl Pr {
    pub fn is_open(&self) -> bool {
        self.state == PrState::Open
    }

    pub fn is_merged(&self) -> bool {
        matches!(self.state, PrState::Merged(_))
    }

    /// Whether all was read that says whether it is clean.
    pub fn is_read_whole(&self) -> bool {
        self.remarks.is_some() && self.clean.is_read_whole()
    }

    /// Whether it can't go into its target as it is. The checks and GitHub's word on
    /// merging can be read at different times, and one of them is enough.
    pub fn has_conflict(&self) -> bool {
        let is_blocked = matches!(&self.merge, MergeState::Blocked { by, .. } if by.contains(&MergeBlock::Conflict));
        is_blocked || self.clean.flaws().contains(&Flaw::Conflict)
    }

    /// How many threads are open that nobody has read, so that it is unknown who
    /// waits there. `None` if there are none, or if that is unknown too.
    pub fn unread_threads(&self) -> Option<u32> {
        let unread = self.open_threads.filter(|_| self.remarks.is_none());
        unread.filter(|count| *count > 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Merged(Timestamp),
    /// Without a merge.
    Closed(Timestamp),
}

impl PrState {
    /// When it was merged or closed.
    pub fn ended(self) -> Option<Timestamp> {
        match self {
            Self::Open => None,
            Self::Merged(at) | Self::Closed(at) => Some(at),
        }
    }
}

/// Why a pull request belongs to its story, the surest reason first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    /// The user said so, also if it is that there is no story.
    Manual,
    Branch,
    Title,
    /// Only the text names the story.
    Guess,
    None,
}

/// A comment, a remark about a line or the text of a review, without its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkHead {
    pub id: RemarkId,
    pub author: Person,
    pub from_ai: bool,
    pub kind: RemarkKind,
    pub at: Timestamp,
    /// `None` if it is about the whole pull request.
    pub place: Option<FilePlace>,
    /// Whether it still waits for an answer.
    pub open: bool,
    /// When its text was changed the last time, `None` if it never was.
    #[serde(default)]
    pub edited: Option<Timestamp>,
    /// Only of a remark about lines.
    #[serde(default)]
    pub thread: Option<ThreadHead>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadHead {
    pub id: ThreadId,
    pub is_resolved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub person: Person,
    /// Whether `person` is a team, of which anybody can answer.
    pub is_team: bool,
    pub verdict: Verdict,
    /// When the review was asked for or given. `None` if GitHub didn't tell.
    pub asked: Option<Timestamp>,
    /// What was reviewed. `None` before the review, or if it is unknown.
    pub commit: Option<Sha>,
    /// Only of an AI.
    pub ai: Option<AiReview>,
}

impl Review {
    /// The name, with a mark if it is a team.
    pub fn name(&self) -> String {
        let mark = if self.is_team { " (team)" } else { "" };
        format!("{}{mark}", self.person.name)
    }
}

/// What shows whether an AI really reviewed: one that could not looks like one
/// that had nothing to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiReview {
    /// In the words of GitHub, such as `balanced`.
    pub effort: Option<String>,
    pub first_line: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    /// Nothing was said yet.
    Waiting,
    Approved,
    ChangesRequested,
    /// Neither yes nor no.
    Commented,
    /// Somebody made the review count no more.
    Dismissed,
}
