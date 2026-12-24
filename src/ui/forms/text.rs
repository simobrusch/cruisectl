//! Answers to what others wrote about a pull request.

use super::{NOT_YET, Opened};
use crate::domain::{PrId, Snapshot};

/// What to do with the remark under the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Reply,
    /// It is settled.
    Agree,
    /// It is wrong, with a reason.
    Reject,
}

/// For the Review tab.
pub fn open(_: &PrId, _: Wish, _: &Snapshot) -> Result<Opened, String> {
    Err(NOT_YET.into())
}
