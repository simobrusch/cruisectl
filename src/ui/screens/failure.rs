//! Why a run failed, on the whole screen, and the log of a step.

use crate::domain::Snapshot;
use crate::ui::forms::{NOT_YET, Opened};

/// For the run with this ID.
pub fn open(_run: u64, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
