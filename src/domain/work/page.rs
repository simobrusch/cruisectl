//! All that is known about one work. It is only read while somebody looks at it, since it
//! can be long, and it is never part of a snapshot.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Hold, Need, Open, Spent, Step};

/// All of its texts are safe to show.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkPage {
    /// The title of the story as an agent has read it last.
    pub title: Option<String>,
    /// When we saw last that somebody had changed the story since an agent read it.
    pub story_changed: Option<Timestamp>,
    /// The newest steps, the oldest of them first.
    pub steps: Vec<PastStep>,
    /// How many steps came before these.
    pub earlier: usize,
    pub plan: Option<SeenPlan>,
    pub tests: Option<SeenTests>,
    /// What is missing here, in whole sentences. Without this, it would look as if there
    /// had been nothing.
    pub unread: Vec<String>,
}

/// Its texts must not get into a log.
impl fmt::Debug for WorkPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkPage")
            .field("steps", &self.steps.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastStep {
    pub id: Uuid,
    pub step: Step,
    pub began: Timestamp,
    /// `None` as long as nobody knows of an end.
    pub end: Option<PastEnd>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastEnd {
    pub at: Timestamp,
    pub how: HowEnded,
    /// `None` if nobody knows.
    pub spent: Option<Spent>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HowEnded {
    Done,
    /// It did what it should and found something that is in the way.
    Found(String),
    Failed(String),
    /// The work was over before anybody could tell.
    Unknown,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenPlan {
    pub text: String,
    pub at: Timestamp,
    /// The story has changed since.
    pub is_old: bool,
}

/// The last run of our own tests.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenTests {
    /// `None` if the settings name no command, so nobody has tested anything.
    pub command: Option<String>,
    pub how: TestsEnd,
    /// The end of what they wrote.
    pub output: String,
    /// What the sandbox kept from them.
    pub blocked: Vec<String>,
    /// Nothing limited their memory.
    pub is_memory_open: bool,
    pub at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestsEnd {
    NotRun,
    Passed,
    Code(i32),
    Signal,
    TimeUp,
}

impl Hold {
    /// The texts from outside in this question. Its words show only the beginning of each.
    pub fn texts(&self) -> Vec<&str> {
        let Self::Needs(need) = self else {
            return Vec::new();
        };
        match need {
            Need::StepFailed { why: text, .. }
            | Need::Login(text)
            | Need::GaveUp(text)
            | Need::CheckNeedsYou(text) => vec![text],
            Need::NotReadable(parts) => parts.iter().map(String::as_str).collect(),
            Need::RoundsUsed(open)
            | Need::NoProgress { open, .. }
            | Need::NotCleanWithTeam(open) => orders(open).collect(),
            Need::NotFinished { left, points } => {
                let left = orders(&left.orders).chain(orders(&left.done));
                left.chain(orders(points)).collect()
            }
            Need::Stalled(_)
            | Need::StepLimit { .. }
            | Need::UsageLimit
            | Need::StepUnclear(_)
            | Need::TestsRed
            | Need::NoChange
            | Need::WorkLimit(_)
            | Need::RerunsUsed { .. }
            | Need::MergesUsed
            | Need::ReviewsUsed
            | Need::ForeignCommit
            | Need::PrClosed(_)
            | Need::ConflictUnclear
            | Need::Unproven(_)
            | Need::WaitedTooLong(_) => Vec::new(),
        }
    }
}

/// What the user wants of these points, in their words.
fn orders(points: &[Open]) -> impl Iterator<Item = &str> {
    points.iter().filter_map(|point| match point {
        Open::Wish { text, .. } => Some(text.as_str()),
        _ => None,
    })
}
