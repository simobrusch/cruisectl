//! A review of a pull request, and its way to the team.

use super::{NOT_YET, Opened};
use crate::domain::{PrId, Snapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Approve,
    RequestChanges,
    /// A note on the line under the cursor.
    Note,
    SendToTeam,
}

/// For a pull request.
pub fn open(_: &PrId, _: Wish, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
