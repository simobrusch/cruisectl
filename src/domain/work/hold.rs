//! What a work waits for, and what it asks the user.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{LimitKind, Step};
use crate::domain::weakened::WeakId;
use crate::domain::{Gap, PrId, ReadyAnswer, RemarkId, Sha};

/// A finding of our own reviewer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FindingId(pub String);

/// An order of the user. The work counts them, and no number comes twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OrderId(pub u64);

/// Why a work does nothing until the user acts. Only a merge ends one of these
/// by itself, or a pull request that the team closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hold {
    Paused,
    /// The user works in the folder. The loop doesn't touch it.
    TakenOver,
    AskPush,
    /// These need a reason from the user, or have to be undone.
    Weakened(Vec<WeakId>),
    Needs(Need),
}

impl Hold {
    /// Whether it asks about a step on GitHub, so that another login there can help.
    pub fn takes_other_login(&self) -> bool {
        matches!(self, Self::Needs(Need::StepFailed { step, .. }) if step.needs_login())
    }
}

/// A question to the user. The words for it are in `text.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Need {
    /// The story isn't ready for an agent.
    NotReady(ReadyAnswer),
    /// Why nobody could tell whether the story is ready.
    NotChecked(String),
    StepFailed {
        step: Step,
        #[serde(default)]
        why: String,
    },
    Stalled(Step),
    /// One step reached its limit.
    StepLimit {
        step: Step,
        kind: LimitKind,
    },
    /// The provider's limit is reached, and nobody knows for how long.
    UsageLimit,
    /// The command to log in with.
    Login(String),
    /// The same for the agent that reviews, which can be another program.
    ReviewerLogin(String),
    /// What the agent says.
    GaveUp(String),
    /// The step gave something that doesn't belong to it.
    StepUnclear(Step),
    /// Our own tests failed too often in a row.
    TestsRed,
    /// The agent built nothing.
    NoChange,
    /// The whole work reached its limit.
    WorkLimit(LimitKind),
    RoundsUsed(Vec<Open>),
    NoProgress {
        sign: Standstill,
        /// The points that the agent was told about. If the user goes on, those
        /// of them that are orders are dropped.
        #[serde(default)]
        open: Vec<Open>,
    },
    /// The run was cancelled again after we started it as often as we may.
    RerunsUsed {
        run: u64,
    },
    /// The main branch was merged as often as we may, and conflicts again.
    MergesUsed,
    /// Our reviewer read as many commits as it may without the user.
    ReviewsUsed,
    /// The agent has rejected these, and our reviewer still holds them up. The user decides
    /// about each.
    Disputed(Vec<Open>),
    /// People can read the pull request now, but there is still something to do
    /// for it. The user can have it finished or leave it out.
    NotFinished {
        #[serde(default)]
        left: LeftOver,
        /// The other points that are open, such as a failed check.
        #[serde(default)]
        points: Vec<Open>,
    },
    /// The branch on GitHub has a commit that we don't know.
    ForeignCommit,
    PrClosed(PrId),
    /// GitHub sees a conflict, Git sees nothing to merge.
    ConflictUnclear,
    /// A check that no agent can help with.
    CheckNeedsYou(String),
    /// Nobody can prove that it is clean.
    Unproven(Vec<Gap>),
    /// The team has the pull request, and these came up since.
    NotCleanWithTeam(Vec<Open>),
    WaitedTooLong(Why),
    /// The parts of the saved work that this version can't read.
    NotReadable(Vec<String>),
}

/// What the user wanted or made and GitHub doesn't have.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftOver {
    /// Orders of the user that nobody has carried out.
    pub orders: Vec<Open>,
    /// Orders that an agent has carried out, but only in the folder.
    pub done: Vec<Open>,
    /// A commit that is only here.
    pub commit: Option<Sha>,
    pub change: Change,
    /// There may be more, since a part of the saved work couldn't be read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_incomplete: bool,
}

/// Whether the folder has something that isn't committed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    #[default]
    No,
    Yes,
    /// A step was cut short, and nobody has looked at the folder since.
    Unread,
    /// The user still had the folder when the work ended.
    Theirs,
}

/// How we see that a fix got nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standstill {
    NothingChanged,
    /// The files are as they were before.
    OldTree,
    /// Nobody has seen or remembers all files that the folder had since the
    /// last push, so it may have had these.
    MaybeOldTree,
    /// The same check failed with the same first error.
    SameFailure,
    /// The agent undid a weakened check, and the files are as they were before.
    Undone,
}

/// Something that is left to do before the pull request can be clean.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Open {
    Check {
        name: String,
        run: Option<u64>,
        job: Option<u64>,
    },
    Remark(RemarkId),
    Finding(FindingId),
    /// The files in conflict; empty if only GitHub has seen it.
    Conflict(Vec<String>),
    /// What the user wants, in their words.
    Wish {
        id: OrderId,
        text: String,
    },
    /// The user wants this weakened check to be undone.
    Undo {
        id: OrderId,
        check: WeakId,
    },
    /// Somebody weakened it after the last push.
    Weakened(WeakId),
}

impl Open {
    /// The ID if it is an order of the user. GitHub shows when anything else is
    /// settled.
    pub fn order(&self) -> Option<OrderId> {
        match self {
            Self::Wish { id, .. } | Self::Undo { id, .. } => Some(*id),
            _ => None,
        }
    }
}

/// What an agent says about a point that it was told about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub point: Open,
    pub how: Settled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Settled {
    /// Only a claim. The files, the tests and the next review show whether it
    /// is true.
    Fixed,
    /// The reason. Only the comments of an AI can be rejected.
    Rejected(String),
}

/// A comment of an AI that the agent rejected. It isn't open any more, but the
/// user sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejection {
    pub point: Open,
    pub reason: String,
}

/// A wait that ends by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub why: Why,
    #[serde(default)]
    pub since: Timestamp,
    /// When it ends, if somebody said so.
    pub until: Option<Timestamp>,
}

/// How long something has been waited for, as far as somebody looked. Time in
/// which the computer slept doesn't count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waited {
    pub why: Why,
    #[serde(default)]
    pub seconds: u64,
    /// When somebody looked last.
    #[serde(default)]
    pub looked: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// Other works have all the agents.
    Slot,
    UsageLimit,
    ChecksRunning,
    /// The push is so new that checks may still start.
    ChecksStarting,
    /// No check started, or GitHub couldn't start it.
    ChecksDown,
    AiReview,
    /// The findings of our reviewer for this commit are missing.
    OwnReview,
    /// The agent has rejected comments, and its reasons aren't there yet.
    Answers,
    /// GitHub doesn't answer, or not completely.
    Unreachable,
    /// GitHub shows another commit than the one that we pushed.
    OtherHead,
    /// Nobody can tell yet how a step ended.
    StepUnclear,
}
