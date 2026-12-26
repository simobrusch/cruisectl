//! What the user has to read before they settle what a work can't go on without: checks
//! that an agent has weakened, or a finding about which two agents disagree.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Open, WeakId};
use crate::domain::review::{AiFinding, Described, LeftOut};
use crate::domain::weakened::WeakChange;

/// All of its texts are safe to show.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToSettle {
    /// Since when the work asks this. An answer to another question changes nothing.
    pub since: Timestamp,
    pub what: Unsettled,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unsettled {
    /// All that the question names, in its order.
    Weakened(Vec<AskedChange>),
    Disputed(Dispute),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedChange {
    pub id: WeakId,
    /// `None` if nobody knows any more what it was.
    pub change: Option<WeakChange>,
}

/// What the newest review and the writer say.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispute {
    /// The program that reviewed, or `None` if nobody knows.
    pub by: Option<String>,
    /// All that the question names, in its order.
    pub points: Vec<AskedPoint>,
    /// `None` if the reviewer didn't get the description, or nobody knows.
    pub description: Option<Described>,
    /// What the reviewer has looked at.
    pub checked: Vec<String>,
    /// What it said besides that was only counted.
    pub left_out: LeftOut,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedPoint {
    pub point: Open,
    /// `None` if it can't be read any more.
    pub finding: Option<AiFinding>,
    /// Why the writer has rejected it, as far as it's known.
    pub reason: Option<String>,
    /// The user has decided about it, but nobody can read any more what.
    pub is_answer_lost: bool,
}

/// Its texts must not get into a log.
impl fmt::Debug for ToSettle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, count) = match &self.what {
            Unsettled::Weakened(changes) => ("weakened", changes.len()),
            Unsettled::Disputed(dispute) => ("disputed", dispute.points.len()),
        };
        f.debug_struct("ToSettle")
            .field("since", &self.since)
            .field(what, &count)
            .finish_non_exhaustive()
    }
}
