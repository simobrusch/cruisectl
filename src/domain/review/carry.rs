//! What becomes of the findings that are known already.

use serde::Deserialize;

use super::places::Files;
use super::{AiFinding, FindingState, Reply, Said};
use crate::domain::Sha;

/// What the reviewer says about an earlier finding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Now {
    Gone,
    /// The reviewer can't tell, or says nothing about it.
    #[default]
    Unsure,
    StillThere,
}

#[derive(Clone, Default)]
pub(super) struct Word {
    pub now: Now,
    pub line: Option<serde_json::Number>,
    pub more: Option<Said>,
}

impl FindingState {
    /// The state after one more review. Only the reviewer can take back what it
    /// has found, so its silence never settles a claim of the writer.
    pub(super) fn after(&self, now: Now) -> Self {
        match (now, self.clone()) {
            (now, Self::Rejected { reason, reply }) => Self::Rejected {
                reason,
                reply: match (now, reply) {
                    (Now::Gone, _) | (Now::Unsure, Reply::Agrees) => Reply::Agrees,
                    _ => Reply::No,
                },
            },
            (Now::StillThere, _) => Self::Open,
            (Now::Gone, Self::Open) => Self::Gone { fixed: None },
            (Now::Gone, Self::Fixed(commit)) => Self::Gone {
                fixed: Some(commit),
            },
            (_, state) => state,
        }
    }
}

/// The earlier findings after this review, and those of `new` that nobody has
/// found before. `words` has one for each earlier finding, and `new` has each ID
/// once.
pub(super) fn carry_over(
    earlier: &[AiFinding],
    words: Vec<Word>,
    mut new: Vec<AiFinding>,
    commit: &Sha,
    files: &mut Files,
) -> (Vec<AiFinding>, Vec<AiFinding>) {
    let mut known = Vec::with_capacity(earlier.len());
    for (old, word) in earlier.iter().zip(words) {
        let again = new.iter().position(|one| one.id == old.id);
        let again = again.map(|index| new.remove(index));
        let now = again.as_ref().map_or(word.now, |_| Now::StillThere);
        let weight = again
            .as_ref()
            .map_or(old.weight, |it| it.weight.max(old.weight));
        let is_seen = now == Now::StillThere;
        let place = match again {
            Some(again) => again.place,
            // The old number may be another line in this commit.
            None if is_seen => {
                (old.place.as_ref()).and_then(|place| files.place(&place.path, word.line.as_ref()))
            }
            None => old.place.clone(),
        };
        known.push(AiFinding {
            place,
            weight,
            state: old.state.after(now),
            seen: if is_seen { commit } else { &old.seen }.clone(),
            more: word.more,
            ..old.clone()
        });
    }
    (known, new)
}
