//! What can happen to a work, and what it orders.

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{FindingId, Open, PrState, Spent, StepEnd, StepRecord, Tree, WeakId, Work, Yield};
use crate::domain::{Evidence, PrId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The work may begin, or it has got an agent.
    Start,
    Ended {
        /// The ID of the step, so that an old one can't end a new one.
        step: Uuid,
        end: StepEnd,
        spent: Spent,
    },
    /// The answer to [`Order::LookUp`]. It may also answer [`Order::Do`], if
    /// something was in the way.
    Found {
        step: Uuid,
        found: Found,
        /// What the step used up, if a log or the program tells. Without it the
        /// time since the step began counts, and its price is unknown.
        spent: Option<Spent>,
    },
    /// What GitHub and our reviewer say now.
    Facts(Box<Facts>),
    User(Wish),
    /// Some time has passed. Once a minute is enough. It never leads to a
    /// question, only to a new look.
    Time,
}

/// What really happened to a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Done(Yield),
    /// It didn't happen or isn't finished, and nothing of it runs any more.
    NotDone,
    /// Nobody can tell now, for example because GitHub doesn't answer.
    Unclear,
    /// Nobody could look, for this reason. With `again`, another look may work.
    Failed {
        why: String,
        again: bool,
    },
    /// The branch on GitHub has a commit that we don't know.
    ForeignCommit,
    /// The branch has a pull request that somebody closed or merged.
    ClosedPr(PrId),
}

/// All that is known about the pull request of a work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub evidence: Evidence,
    /// The open findings of our reviewer that matter. `None` if there is no
    /// review of this commit.
    pub findings: Option<Vec<FindingId>>,
    /// What the agent has rejected and the reviewer still holds up. Only the user can
    /// settle it.
    pub disputes: Vec<Open>,
    /// What the agent has rejected and no reviewer has judged since.
    pub unjudged: Vec<Open>,
    /// Our review of this commit isn't enough: the agent has rejected something since that
    /// no reviewer has seen, or it found more than we keep.
    pub wants_review: bool,
    /// The weakened checks that nobody has accepted.
    pub weakened: Vec<WeakId>,
    pub errors: Vec<FirstError>,
    /// What the pull request is called now.
    pub title: String,
    /// Whether the title is still ours and there is another one to try.
    pub can_retitle: bool,
    pub since_push: SignedDuration,
    pub pr: PrState,
}

/// The first error in the log of a failed check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstError {
    pub check: String,
    pub text: String,
}

/// What the user wants from a work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wish {
    Pause,
    /// Go on, whatever the question was. It is also the yes to a push. It does nothing if
    /// the question needs more than a yes.
    Go,
    /// The same for a failed push or a failed step on GitHub, but from now on as another login.
    GoAs {
        /// The ID of the person who is logged in.
        me: String,
        /// [`Work::since`] as the user saw it, since this must not answer a question that
        /// came later.
        seen: Timestamp,
    },
    TakeOver,
    /// The user is done in the folder, and nothing runs there any more. These
    /// are the files that it has now.
    HandBack(Tree),
    /// The user gave a reason for these weakened checks.
    Accept(Vec<WeakId>),
    /// The agent has to undo the weakened checks.
    Undo,
    /// What the user says about something that the agent has rejected, or that our reviewer
    /// has found.
    Decide {
        point: Open,
        /// It has to be fixed, whatever the agent says. Otherwise nobody has to do anything
        /// about it.
        is_wanted: bool,
    },
    /// The agent has to do this too.
    SendBack(String),
    /// The user has sent the pull request to the team.
    Sent,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Do(StepRecord),
    /// Finds out what the step did, and changes nothing.
    LookUp(StepRecord),
    /// Reads what GitHub and our reviewer say now. The answer is
    /// [`Event::Facts`].
    ReadFacts,
    /// Ends the step that runs.
    Stop,
}

/// The work has to be saved before the order is carried out.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub struct Next {
    pub work: Work,
    pub order: Option<Order>,
}

impl Next {
    /// Nothing to do but to save the work.
    pub(super) fn rest(work: Work) -> Self {
        Self { work, order: None }
    }
}
