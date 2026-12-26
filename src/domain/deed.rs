//! What can be done on GitHub in the user's name.
//!
//! A deed is no [`Action`](super::Action): it moves no card and can't be undone.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{
    Answered, LineRemark, MergeMethod, PrId, RemarkId, ReviewKind, SeenRemark, Sha, StoryKey,
    ThreadId,
};

mod errand;
mod question;

pub use errand::{
    Cancelled, DeedId, Doubt, Ended, Errand, KeptText, MadeItem, StartNames, TextRef,
};
pub use question::{Ask, question, question_about};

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
        /// When the text that the user saw was changed the last time. The answer is
        /// about no other one.
        #[serde(default)]
        edited: Option<Timestamp>,
    },
    /// Stays on this computer. The remark is as open as GitHub says.
    ForgetAnswer {
        pr: PrId,
        remark: RemarkId,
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
        /// The remarks that the user saw there. Nobody may resolve what they haven't
        /// read.
        #[serde(default)]
        seen: Vec<SeenRemark>,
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
    Retitle {
        pr: PrId,
        title: String,
        /// The title that it has now, as far as we know. Another one is from somebody else.
        was: String,
    },
    Merge {
        pr: PrId,
        head: Sha,
        /// The branch that it goes into, as the user saw it. Others can change that, and
        /// GitHub does it itself when the branch is gone.
        #[serde(default)]
        base: String,
        /// `None` if the merge queue decides, which also makes the texts itself.
        method: Option<MergeMethod>,
        title: String,
        body: String,
    },
    /// Only the branch of a merged pull request, as long as it is still at the
    /// commit that was merged.
    DeleteBranch {
        pr: PrId,
        branch: String,
        head: Sha,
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
        /// Without letting its jobs clean up. Only after a cancel that didn't work.
        force: bool,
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
            | Self::DeleteBranch { head, .. }
            | Self::Deploy { head, .. } => Some(head),
            _ => None,
        }
    }

    /// Whether the user has written something that would be a loss.
    pub fn has_text(&self) -> bool {
        let is_there = |text: &str| !text.trim().is_empty();
        match self {
            Self::Comment { body, .. } | Self::Reply { body, .. } => is_there(body),
            Self::Review { body, lines, .. } => is_there(body) || !lines.is_empty(),
            Self::Open { title, body, .. } | Self::Merge { title, body, .. } => {
                is_there(title) || is_there(body)
            }
            Self::Describe { part, .. } => is_there(part),
            Self::Retitle { title, .. } => is_there(title),
            Self::Deploy { comment, .. } => is_there(comment),
            Self::Answer {
                answer: Answered::Rejected(why),
                ..
            } => is_there(why),
            _ => false,
        }
    }

    /// The same without what the user wrote, which must not lie around for longer
    /// than it takes to send it.
    #[must_use]
    pub fn without_text(&self) -> Self {
        let mut deed = self.clone();
        match &mut deed {
            Self::Comment { body, .. } | Self::Reply { body, .. } => body.clear(),
            Self::Review { body, lines, .. } => {
                body.clear();
                lines.clear();
            }
            Self::Open { title, body, .. } | Self::Merge { title, body, .. } => {
                title.clear();
                body.clear();
            }
            Self::Describe { part, .. } => part.clear(),
            Self::Retitle { title, was, .. } => {
                title.clear();
                was.clear();
            }
            Self::Deploy { comment, .. } => comment.clear(),
            Self::Start { inputs, .. } => inputs.clear(),
            Self::Answer {
                answer: Answered::Rejected(why),
                ..
            } => why.clear(),
            Self::Link { .. }
            | Self::ForgetLink { .. }
            | Self::Answer { .. }
            | Self::ForgetAnswer { .. }
            | Self::Resolve { .. }
            | Self::SetDraft { .. }
            | Self::AskReviewers { .. }
            | Self::AskCopilot { .. }
            | Self::DeleteBranch { .. }
            | Self::Rerun { .. }
            | Self::Cancel { .. } => {}
        }
        deed
    }

    /// Whether only its time tells it from others that look the same on GitHub.
    pub fn is_sought_by_time(&self) -> bool {
        matches!(
            self,
            Self::Comment { .. }
                | Self::Reply { .. }
                | Self::Review { .. }
                | Self::AskCopilot { .. }
                | Self::Start { .. }
                | Self::Deploy { .. }
        )
    }
}

/// The hash of our part of a description, or `None` if there is none yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartHash(pub Option<String>);

/// Whether this is the login of Copilot, whose reviews can cost money. An app can have a
/// name that only begins like it.
pub fn is_copilot(login: &str) -> bool {
    let login = login.trim().trim_start_matches('@').to_lowercase();
    let name = login.strip_suffix("[bot]").unwrap_or(&login);
    ["copilot", "copilot-pull-request-reviewer"].contains(&name)
}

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
    /// It is done, but somebody else can have changed the same text around that moment.
    /// GitHub keeps the last one, so what they wrote would be gone.
    DoneOver,
    Opened(PrId),
    /// The new comment or answer.
    Commented(RemarkId),
    /// The new commit.
    Merged(Sha),
    /// GitHub merges it later, when its turn comes.
    Queued,
    /// GitHub took it, but the result comes later. If it says no then, looking
    /// for the deed brings the reason. With the ID that GitHub gave for that.
    Pending(Option<String>),
    /// The new run, if GitHub named it.
    Started(Option<u64>),
}

#[cfg(test)]
mod tests;
