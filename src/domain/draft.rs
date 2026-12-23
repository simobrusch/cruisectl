//! A review that the user writes, before it is sent.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{PrId, Sha};

/// It is kept on this computer until it was sent or thrown away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDraft {
    pub pr: PrId,
    /// The commit that the user read. The notes on lines are about this one.
    pub head: Sha,
    /// `None` as long as the user has not decided.
    pub verdict: Option<ReviewKind>,
    pub body: String,
    pub lines: Vec<LineRemark>,
    /// When it was changed last.
    pub at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewKind {
    Approve,
    RequestChanges,
    Comment,
}

/// A remark about lines of the change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRemark {
    pub path: String,
    pub side: Side,
    /// The last line that it is about.
    pub line: u32,
    /// The first one, if there are several. It is on the same side.
    pub from: Option<u32>,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// As it was before the change.
    Old,
    New,
}
