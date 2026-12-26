//! What the automatic loop may do on GitHub.
//!
//! A deed of the loop is a type of its own. So nothing that belongs to a person,
//! such as a merge or an approval, can even be written down there. This works:
//!
//! ```
//! use cruisectl::ports::{LoopDeed, LoopHands};
//! async fn act(hands: &dyn LoopHands, deed: LoopDeed) {
//!     let _ = hands.make("me", &deed).await;
//! }
//! ```
//!
//! With any other deed it doesn't compile:
//!
//! ```compile_fail,E0308
//! use cruisectl::domain::Deed;
//! use cruisectl::ports::LoopHands;
//! async fn act(hands: &dyn LoopHands, deed: Deed) {
//!     let _ = hands.make("me", &deed).await;
//! }
//! ```

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;

use super::{Found, GitHubHands, PortError, Sent};
use crate::domain::{Answered, Deed, Effort, Made, PartHash, PrId, RemarkId, RerunWhat, Sha};

/// All that the loop ever does on GitHub.
#[derive(Clone, PartialEq, Eq)]
pub enum LoopDeed {
    /// Always as a draft. Only the user shows it to the team.
    Open {
        repo: String,
        branch: String,
        base: String,
        title: String,
        body: String,
    },
    /// Changes only our own part of the description.
    Describe {
        pr: PrId,
        part: String,
        /// The part that is there now, as far as we know.
        was: PartHash,
    },
    /// Changes only a title that is still ours.
    Retitle {
        pr: PrId,
        title: String,
        was: String,
    },
    AskCopilot {
        pr: PrId,
        head: Sha,
        effort: Effort,
    },
    Rerun {
        repo: String,
        run: u64,
        attempt: u32,
        what: RerunWhat,
    },
    /// Stays on this computer.
    Answer {
        pr: PrId,
        remark: RemarkId,
        answer: Answered,
        /// See [`Deed::Answer`].
        edited: Option<Timestamp>,
    },
}

impl LoopDeed {
    fn name(&self) -> &'static str {
        match self {
            Self::Open { .. } => "Open",
            Self::Describe { .. } => "Describe",
            Self::Retitle { .. } => "Retitle",
            Self::AskCopilot { .. } => "AskCopilot",
            Self::Rerun { .. } => "Rerun",
            Self::Answer { .. } => "Answer",
        }
    }
}

/// Only what it is. Its texts can come from a story or an agent.
impl fmt::Debug for LoopDeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl From<LoopDeed> for Deed {
    fn from(deed: LoopDeed) -> Self {
        match deed {
            LoopDeed::Open {
                repo,
                branch,
                base,
                title,
                body,
            } => Self::Open {
                repo,
                branch,
                base,
                title,
                body,
                draft: true,
            },
            LoopDeed::Describe { pr, part, was } => Self::Describe { pr, part, was },
            LoopDeed::Retitle { pr, title, was } => Self::Retitle { pr, title, was },
            LoopDeed::AskCopilot { pr, head, effort } => Self::AskCopilot { pr, head, effort },
            LoopDeed::Rerun {
                repo,
                run,
                attempt,
                what,
            } => Self::Rerun {
                repo,
                run,
                attempt,
                what,
            },
            LoopDeed::Answer {
                pr,
                remark,
                answer,
                edited,
            } => Self::Answer {
                pr,
                remark,
                answer,
                edited,
            },
        }
    }
}

/// Acts in the user's name for a work. Never give this to code that runs for an
/// agent. The same holds for `me`, for the answers and for errors as in
/// [`GitHubHands`].
#[async_trait]
pub trait LoopHands: Send + Sync {
    /// Sends the deed once and never again.
    async fn make(&self, me: &str, deed: &LoopDeed) -> Result<Made, PortError>;

    /// Looks for a deed that may have been sent.
    async fn find_out(&self, me: &str, deed: &LoopDeed, sent: &Sent) -> Result<Found, PortError>;

    /// What time it is for GitHub.
    async fn now(&self) -> Option<Timestamp>;
}

/// The hands of the user, of which the loop gets only these few moves.
pub struct FewHands(Arc<dyn GitHubHands>);

impl FewHands {
    pub fn new(hands: Arc<dyn GitHubHands>) -> Self {
        Self(hands)
    }
}

#[async_trait]
impl LoopHands for FewHands {
    async fn make(&self, me: &str, deed: &LoopDeed) -> Result<Made, PortError> {
        stays_here(deed)?;
        self.0.make(me, &deed.clone().into()).await
    }

    async fn find_out(&self, me: &str, deed: &LoopDeed, sent: &Sent) -> Result<Found, PortError> {
        stays_here(deed)?;
        self.0.find_out(me, &deed.clone().into(), sent).await
    }

    async fn now(&self) -> Option<Timestamp> {
        self.0.now().await
    }
}

/// An error for what GitHub must not get.
fn stays_here(deed: &LoopDeed) -> Result<(), PortError> {
    match deed {
        LoopDeed::Answer { .. } => Err(PortError::NotSent(
            "This answer stays on your computer and is nothing for GitHub.".into(),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
