//! The steps of a work and how they end.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Answer, Open, WeakId};
use crate::domain::{PrId, Sha};

/// Does one thing. Its end is saved before the next one starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Step {
    Folder,
    Plan,
    Build,
    Test,
    Commit,
    /// Looks for weakened checks, always before a push.
    Inspect,
    Push,
    /// Opens the draft pull request.
    Open,
    AskCopilot,
    Review,
    /// Writes our part of the text of the pull request.
    Describe,
    /// Starts a workflow run again that has got this far. A higher attempt of
    /// the run shows that it was done.
    Rerun {
        run: u64,
        attempt: u32,
    },
    Fix,
    MergeMain,
    /// Finds out which files the folder has after a step was cut short. It
    /// comes before anything else, whatever the next step is.
    ReadFolder,
}

impl Step {
    /// Whether an agent does it, so that it needs one of the slots.
    pub fn needs_agent(self) -> bool {
        matches!(self, Self::Plan | Self::Build | Self::Review | Self::Fix)
    }

    /// Whether files can be others afterwards. The agents of the other steps may
    /// only read.
    pub fn changes_files(self) -> bool {
        matches!(
            self,
            Self::Folder | Self::Build | Self::Test | Self::Fix | Self::MergeMain
        )
    }

    /// Whether it is done with the login of the user at GitHub. A push is not: Git has its
    /// own.
    pub fn needs_login(self) -> bool {
        matches!(
            self,
            Self::Open | Self::AskCopilot | Self::Describe | Self::Rerun { .. }
        )
    }

    /// Whether others see it and it must not happen twice. Such a step always
    /// looks first, even at its first try.
    pub fn looks_first(self) -> bool {
        matches!(
            self,
            Self::Push | Self::Open | Self::AskCopilot | Self::Rerun { .. }
        )
    }
}

/// How a step ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepEnd {
    Done(Yield),
    Failed {
        why: String,
        /// Whether another try may help.
        again: bool,
    },
    /// It reached a limit that we set for one step.
    Limit(LimitKind),
    /// The provider's limit. `None` if it doesn't say when it ends.
    UsageLimit {
        until: Option<Timestamp>,
    },
    /// GitHub gave no answer that the agent needs, so it didn't begin. That is no failed try.
    Unreachable,
    /// The command for the user to log in with.
    Login(String),
    /// The agent says that a person has to look, in its words. They are only
    /// shown; nothing may depend on them.
    GaveUp(String),
    /// Nothing moved for too long.
    Stalled,
    /// We stopped it. What it had done by then is unknown.
    Stopped,
}

/// What a finished step gives, as Git, our tests or GitHub show it. A step that
/// gives something else than expected hasn't proven that it is done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Yield {
    /// There is nothing to tell. For the step of an agent it is never enough:
    /// that a program ended says nothing about its work.
    Nothing,
    Folder {
        base: Sha,
        /// The files of that commit.
        tree: Tree,
    },
    /// The files that the folder has now.
    Read(Tree),
    /// The text of the plan.
    Plan(String),
    /// The files after an agent has come to its end, and what it says about the
    /// points that it was told about.
    Files {
        tree: Tree,
        answers: Vec<Answer>,
        /// The points that it was not told about after all, for example since they were
        /// settled meanwhile. They stay open, and nobody expects a change for them.
        #[serde(default)]
        not_told: Vec<Open>,
    },
    /// No agent began, since these points are all that is left, and they are about the title
    /// or the description of the pull request. No change of the files helps there.
    OnlyWords {
        /// The files that the folder has.
        tree: Tree,
        points: Vec<Open>,
    },
    Tested {
        /// The files as the tests have left them.
        tree: Tree,
        /// Also `true` if there is no test command.
        passed: bool,
    },
    /// The newest commit, or `None` if the branch and its files are still as
    /// they were at the last commit that we know.
    Commit(Option<Sha>),
    /// The weakened checks that nobody has accepted.
    Inspected(Vec<WeakId>),
    Pushed(Sha),
    Opened(PrId),
    /// The review has an answer that we could use. Its findings come with the
    /// facts.
    Reviewed,
    MergedMain(Merged),
}

/// How a merge of the main branch went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Merged {
    /// The branch had everything already.
    Nothing,
    Done {
        commit: Sha,
        tree: Tree,
    },
    /// The merge stays half done for the agent.
    Conflict {
        /// The files in conflict.
        files: Vec<String>,
        /// All files, with the marks of the conflict in them.
        tree: Tree,
    },
}

/// Git's ID of the content of a folder. The same files have the same ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Tree(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LimitKind {
    Time,
    Turns,
    Price,
}

/// What agents have used up: of one step alone, or of a work in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spent {
    #[serde(default)]
    pub seconds: u64,
    /// `None` if the program doesn't say.
    pub turns: Option<u64>,
    pub tokens: Option<u64>,
    /// In millionths of a dollar, as the program estimates it.
    pub micro_dollars: Option<u64>,
    /// `false` if a part of it has no known price, so that it cost more.
    #[serde(default)]
    pub is_price_complete: bool,
}

/// Nothing, which costs nothing.
impl Default for Spent {
    fn default() -> Self {
        Self {
            seconds: 0,
            turns: None,
            tokens: None,
            micro_dollars: None,
            is_price_complete: true,
        }
    }
}

impl Spent {
    /// Of a step of an agent in which none began. No agent that did has exactly this: it
    /// takes time.
    pub const NO_AGENT: Self = Self {
        seconds: 0,
        turns: None,
        tokens: None,
        micro_dollars: Some(0),
        is_price_complete: true,
    };

    /// Both together. If one is unknown, the known one counts, so the sum may
    /// be too low.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        let add = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.saturating_add(b)),
            (a, b) => a.or(b),
        };
        Self {
            seconds: self.seconds.saturating_add(other.seconds),
            turns: add(self.turns, other.turns),
            tokens: add(self.tokens, other.tokens),
            micro_dollars: add(self.micro_dollars, other.micro_dollars),
            is_price_complete: self.is_price_complete && other.is_price_complete,
        }
    }
}

/// A step that has begun, saved before anything happens.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact of its own, and any of them go together"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRecord {
    /// Another try has another ID.
    pub id: Uuid,
    pub step: Step,
    /// 0 while we only look whether it is done already.
    #[serde(default = "first")]
    pub attempt: u8,
    #[serde(default)]
    pub before: Before,
    #[serde(default)]
    pub began: Timestamp,
    /// The work has moved on. What the step did still counts, but not where it
    /// would have led.
    #[serde(default)]
    pub is_left: bool,
    /// We stopped it, so that it isn't a failed try if it did nothing.
    #[serde(default)]
    pub is_stopped: bool,
    /// What it used up is counted, although nobody knows yet how it ended.
    #[serde(default)]
    pub is_counted: bool,
    /// Its program has ended, although nobody knows yet how. Until then, an
    /// agent keeps its slot.
    #[serde(default)]
    pub is_gone: bool,
    /// What was said when it failed, until a look shows whether it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

fn first() -> u8 {
    1
}

/// How things were before a step, to find out after a crash what it did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    /// The newest commit of the branch. For a review it is the pushed one, which
    /// is what it has to read.
    pub head: Option<Sha>,
    pub tree: Option<Tree>,
    pub conversation: Option<Conversation>,
    /// The open points that the agent is told about.
    pub told: Vec<Open>,
}

/// A conversation with an agent. We choose its ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: Uuid,
    /// Whether it is known to exist, so that an agent can go on with it. If
    /// not, it has to be begun.
    #[serde(default)]
    pub is_started: bool,
}
