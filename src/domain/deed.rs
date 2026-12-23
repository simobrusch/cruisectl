//! What can be done on GitHub in the user's name.
//!
//! A deed is no [`Action`](super::Action): it moves no card and can't be undone.

use serde::{Deserialize, Serialize};

use super::{
    Answered, LineRemark, MergeMethod, PrId, RemarkId, ReviewKind, Sha, StoryKey, ThreadId,
};

mod question;

pub use question::{Ask, question};

/// One that is about a certain commit names it. If there is a newer one, GitHub
/// has to refuse, because nobody looked at that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deed {
    /// Stays on this computer. Without a story, none is guessed either.
    Link {
        pr: PrId,
        story: Option<StoryKey>,
    },
    /// Stays on this computer. The branch and the title decide again about the
    /// story.
    ForgetLink {
        pr: PrId,
    },
    /// Stays on this computer.
    Answer {
        pr: PrId,
        remark: RemarkId,
        answer: Answered,
    },
    Comment {
        pr: PrId,
        body: String,
    },
    Reply {
        pr: PrId,
        thread: ThreadId,
        body: String,
    },
    Resolve {
        pr: PrId,
        thread: ThreadId,
        resolved: bool,
    },
    Review {
        pr: PrId,
        head: Sha,
        verdict: ReviewKind,
        body: String,
        lines: Vec<LineRemark>,
    },
    Open {
        repo: String,
        branch: String,
        base: String,
        title: String,
        body: String,
        draft: bool,
    },
    SetDraft {
        pr: PrId,
        head: Sha,
        draft: bool,
    },
    AskReviewers {
        pr: PrId,
        head: Sha,
        people: Vec<String>,
    },
    /// Costs money.
    AskCopilot {
        pr: PrId,
        head: Sha,
        effort: Effort,
    },
    /// Changes only our own part of the description, which is between two marks.
    Describe {
        pr: PrId,
        part: String,
        /// The part that the user saw. Another one was changed by somebody else.
        was: PartHash,
    },
    Merge {
        pr: PrId,
        head: Sha,
        method: MergeMethod,
        title: String,
        body: String,
    },
    Rerun {
        repo: String,
        run: u64,
        /// The attempt that the user saw. After another one there is nothing to do.
        attempt: u32,
        what: RerunWhat,
    },
    Cancel {
        repo: String,
        run: u64,
        attempt: u32,
    },
    Start {
        repo: String,
        workflow: u64,
        branch: String,
        inputs: Vec<(String, String)>,
    },
    /// Answers for the environments that a run waits for, by ID and name.
    Deploy {
        repo: String,
        run: u64,
        attempt: u32,
        head: Sha,
        environments: Vec<(u64, String)>,
        approve: bool,
        comment: String,
    },
}

impl Deed {
    /// The commit that it is about. Whoever carries the deed out has to check
    /// that it's still the newest one.
    pub fn head(&self) -> Option<&Sha> {
        match self {
            Self::Review { head, .. }
            | Self::SetDraft { head, .. }
            | Self::AskReviewers { head, .. }
            | Self::AskCopilot { head, .. }
            | Self::Merge { head, .. }
            | Self::Deploy { head, .. } => Some(head),
            _ => None,
        }
    }
}

/// The hash of our part of a description, or `None` if there is none yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartHash(pub Option<String>);

/// How thoroughly Copilot reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    Lite,
    Balanced,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RerunWhat {
    All,
    /// The failed jobs and those that need them.
    Failed,
    /// This job and those that need it.
    Job(u64),
}

/// What the user said to the question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Consent {
    /// Nobody asked yet.
    None,
    Yes,
    Typed(String),
}

/// What GitHub made of a deed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Done,
    Opened(PrId),
    /// The new commit.
    Merged(Sha),
    /// GitHub merges it later, when its turn comes.
    Queued,
    /// GitHub took it, but the result comes later. If it says no then, looking
    /// for the deed brings the reason.
    Pending,
    /// The new run, if GitHub named it.
    Started(Option<u64>),
}

#[cfg(test)]
mod tests;
