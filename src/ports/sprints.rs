//! What a sprint needs that is more than stories moving in and out.

use jiff::Timestamp;

use super::PortError;
use crate::domain::SprintFacts;

/// A sprint to create, which gets its dates when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSprint {
    pub name: String,
    pub goal: String,
}

/// A sprint to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SprintStart {
    /// As the user saw it. If anything differs by now, it doesn't start.
    pub expected: SprintFacts,
    pub goal: String,
    pub starts: Timestamp,
    pub ends: Timestamp,
}

pub(super) fn no_sprints() -> PortError {
    PortError::NotSent("Sprints can't be changed here.".into())
}
