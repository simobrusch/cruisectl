//! Merges a pull request.

use super::{NOT_YET, Opened};
use crate::domain::{PrId, Snapshot};

/// For `:merge`.
pub fn open(_: &PrId, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
