//! Which story a pull request belongs to.

use super::{NOT_YET, Opened};
use crate::domain::{PrId, Snapshot};

/// For `:link`.
pub fn open(_: &PrId, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
