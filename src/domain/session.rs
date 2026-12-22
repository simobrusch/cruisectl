//! Sessions of coding agents.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::StoryKey;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub story: StoryKey,
    pub repo: String,
    pub agent: String,
    pub state: SessionState,
    pub since: Timestamp,
    pub output: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    Working,
    Asking(String),
    Finished,
    Failed(String),
    Stalled,
}
