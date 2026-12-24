//! What an agent gets to do in one step.

use std::time::Duration;

use serde_json::Value;

use crate::ai::Choice;
use crate::domain::work::Conversation;

/// It holds confidential text, so it has no `Debug`.
#[derive(Clone)]
pub struct StepJob {
    pub choice: Choice,
    pub conversation: Conversation,
    pub rights: Rights,
    /// Our own words. Text from anywhere else belongs into `data`.
    pub instructions: String,
    /// Anything that comes from stories, comments, logs or a repo. The agent
    /// gets it as JSON.
    pub data: Value,
    /// The JSON Schema of the answer, if there has to be one. It becomes an
    /// argument, which other programs can see, so all of it must be fixed in
    /// our code.
    pub shape: Option<Value>,
    pub limits: StepLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    /// Can look at files, but has no way to change them or to run a command.
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepLimits {
    pub time: Duration,
    /// How long nothing may move.
    pub quiet: Duration,
    pub turns: u32,
    /// As the program estimates it. The last answer can cost more than is left.
    pub dollars: Option<f64>,
}
