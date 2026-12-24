//! Answers that can lack something.

use super::error::Failed;

/// What GitHub gave. Whether something is missing is a part of it, so whoever uses
/// it has to decide what to say about that.
#[must_use]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found<T> {
    Whole(T),
    /// What is missing must never be shown as empty or as fine.
    Part(T, Missing),
}

/// What an answer lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// GitHub has more items than these, or hides some of them.
    Items,
    /// These parts are `null` because GitHub didn't give them.
    Denied(Vec<Denied>),
}

/// A part of the data that is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied {
    /// Such as `repository.pullRequests.nodes.0.commits`.
    pub path: String,
    pub why: Failed,
}

impl<T> Found<T> {
    pub(super) fn new(value: T, missing: Option<Missing>) -> Self {
        match missing {
            Some(missing) => Self::Part(value, missing),
            None => Self::Whole(value),
        }
    }

    /// The answer, and what it lacks.
    pub fn split(self) -> (T, Option<Missing>) {
        match self {
            Self::Whole(value) => (value, None),
            Self::Part(value, missing) => (value, Some(missing)),
        }
    }
}
