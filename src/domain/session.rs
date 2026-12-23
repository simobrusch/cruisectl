//! Sessions of coding agents, and the user's shells.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{JiraAccount, StoryKey};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Never used again, also not when the session is resumed.
    pub id: Uuid,
    /// Whose story it is, as in the last snapshot before the start.
    #[serde(default)]
    pub account: Option<JiraAccount>,
    pub story: StoryKey,
    pub repo: String,
    pub agent: String,
    pub state: SessionState,
    pub since: Timestamp,
    pub output: String,
    /// What the user should know, such as a login that the agent didn't get.
    #[serde(default)]
    pub notes: Vec<String>,
    /// Whether the agent can go on with the conversation in a new session.
    #[serde(default)]
    pub can_resume: bool,
}

/// A shell of the user, which belongs to no story.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shell {
    pub id: Uuid,
    pub folder: PathBuf,
    pub state: SessionState,
    pub since: Timestamp,
    pub notes: Vec<String>,
}

impl Shell {
    pub fn name(&self) -> String {
        let folder = self.folder.file_name().unwrap_or(self.folder.as_os_str());
        format!("shell in {}", folder.to_string_lossy())
    }
}

/// The end is what became of the process. A program can only tell whether it
/// works or waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    /// The program doesn't tell what it does. Since `quiet_since` it has written
    /// nothing, if it is set.
    Running {
        quiet_since: Option<Timestamp>,
    },
    Working,
    Waiting(Why),
    Finished,
    Failed(String),
    /// For long, the program has shown nothing new and changed no file.
    Stalled,
    /// Someone ended it before it was done.
    Ended(How),
}

/// Why an agent waits for the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Why {
    pub wants: Wants,
    /// What it says about that, or nothing.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wants {
    Unknown,
    Permission,
    Answer,
    Login,
    /// It is done with its turn, and the next one is up to the user.
    Turn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    /// The user stopped it.
    Stopped,
    /// It ended with the engine.
    EngineStopped,
    /// The engine ended without a goodbye, so nobody saw the end.
    EngineLost,
}

impl Why {
    pub fn asks(question: &str) -> Self {
        Self {
            wants: Wants::Answer,
            text: question.into(),
        }
    }
}

impl SessionState {
    /// Whether the agent is at it, as far as anyone can tell.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Running { .. } | Self::Working)
    }

    /// Whether the program has ended.
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Finished | Self::Failed(_) | Self::Ended(_))
    }
}
