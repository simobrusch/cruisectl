//! All that is known about one work. It is only read while somebody looks at it, since it
//! can be long, and it is never part of a snapshot.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Spent, Step, ToSettle};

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
    /// If it asks for more than a yes to go on.
    pub to_settle: Option<ToSettle>,
    pub plan: Option<SeenPlan>,
    pub tests: Option<SeenTests>,
    /// Its work folder, if it is there.
    pub folder: Option<String>,
    /// Nobody could look for that folder.
    pub is_folder_unread: bool,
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
