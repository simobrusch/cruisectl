//! What the agent that wrote the code is told about the open points of its pull
//! request, and what its answers mean.
//!
//! Only `explains` and `task` of a [`FixOrder`] are instructions, and all of
//! these words are ours. Logs, comments and names come from other people, from
//! programs and from AIs, so they are in `data`, where an agent looks at them
//! and never obeys them.
//!
//! A comment of a colleague is never in an order, not even next to one of an AI.
//!
//! An answer settles little. [`Settled::Fixed`] and [`Settled::Rejected`] are
//! claims until the next review, and a point without an answer stays open.
//! Whether nothing is left, only
//! [`ReviewAnswer::is_settled`](crate::domain::review::ReviewAnswer::is_settled)
//! says.

mod answers;
mod log;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::Open;
use crate::domain::review::{AiFinding, ReviewAnswer};
use crate::domain::{Failure, Sha, Talk};

pub use answers::{FixAnswers, NoAnswers, answers_shape, read_answers, settle};

/// An agent does better with a few comments at a time. The rest stays open and
/// comes with the next round.
const MOST_COMMENTS: usize = 50;

/// What the engine has read about the points.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    /// The commit that the checks and the review are about.
    pub head: &'a Sha,
    /// Why runs failed at their newest attempt, by the ID of the run.
    pub failures: &'a [(u64, Failure)],
    /// `None` if nobody could read it.
    pub talk: Option<&'a Talk>,
    /// The newest review of our own.
    pub review: Option<&'a ReviewAnswer>,
    /// The criteria that the reviewer got.
    pub criteria: &'a [String],
    /// Blanks the secrets that cruisectl knows. Every text goes through it
    /// before it is cut, so that no half of one is left.
    pub hide: &'a dyn Fn(&str) -> String,
}

/// It holds confidential text, so it has no `Debug`.
#[derive(Clone, PartialEq)]
pub struct FixOrder {
    /// Empty if there is nothing to tell. Then don't start an agent for it.
    pub data: Map<String, Value>,
    /// What each part of `data` is, one line for each.
    pub explains: String,
    /// What to do about them, and how to answer.
    pub task: String,
    /// The comments by their number in the order, from 1. [`read_answers`] needs
    /// them.
    pub asked: Vec<Asked>,
    /// The points that aren't in the order. They stay open.
    pub not_told: Vec<(Open, NotTold)>,
}

/// A comment that the agent has to answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub point: Open,
    /// The user has decided that it has to be fixed.
    pub is_wanted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotTold {
    /// Nobody has read what it says, or it isn't there any more.
    NotRead,
    /// Nothing has to be done about it any more.
    Settled,
    /// A colleague wrote it. Only the user can answer.
    Colleague,
    /// Only the text of the pull request is wrong. See [`needs_code`].
    Description,
    /// There are too many for one round.
    TooMany,
    /// An order of the user or a weakened check. This order doesn't tell those.
    Elsewhere,
}

/// The order for the points that the agent is told about. Take them from
/// `before.told` of the step, so that the answers fit.
pub fn fix_order(_told: &[Open], _known: &Known) -> FixOrder {
    FixOrder {
        data: Map::new(),
        explains: String::new(),
        task: String::new(),
        asked: Vec::new(),
        not_told: Vec::new(),
    }
}

/// Whether the files have to change because of a finding. One that is only about
/// the title or the description of the pull request is for the step that writes
/// them: the writer of the code can't change them. If a criterion isn't met
/// because of it, better words alone don't help.
pub fn needs_code(_finding: &AiFinding) -> bool {
    false
}
