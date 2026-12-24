//! Lets a run go on that waits for an approval, or stops it there.

use super::{NOT_YET, Opened};
use crate::domain::Snapshot;

/// For a run and whether it may go on.
pub fn open(_run: u64, _approve: bool, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
