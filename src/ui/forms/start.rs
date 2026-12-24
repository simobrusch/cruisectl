//! Starts a workflow, runs it again or cancels it.

use super::{NOT_YET, Opened};
use crate::domain::{PrId, Snapshot};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    /// A run of its own, on the branch of this pull request if there is one.
    New(Option<PrId>),
    /// The run with this ID once more.
    Again(u64),
    Cancel(u64),
}

/// For `:run` and for a run under the cursor.
pub fn open(_: &Wish, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
