//! What becomes of the findings that are known already.

use serde::Deserialize;

use super::places::Files;
use super::{AiFinding, By, FindingState, Said, Weight};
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
    /// The state after one more review. The user has the last word about a
    /// finding, and the writer never has it.
    pub(super) fn after(&self, now: Now, weight: Weight) -> Self {
        match (now, self.clone()) {
            (
                Now::StillThere,
                Self::Rejected {
                    reason,
                    by: By::Writer,
                },
            ) if weight == Weight::High => Self::Disputed { reason },
            (Now::StillThere, Self::Gone) | (Now::StillThere | Now::Unsure, Self::Fixed(_)) => {
                Self::Open
            }
            (Now::Gone, Self::Open | Self::Fixed(_) | Self::Wanted) => Self::Gone,
            (Now::Gone, Self::Disputed { reason }) => Self::Rejected {
                reason,
                by: By::Writer,
            },
            (_, state) => state,
        }
    }
}

/// All findings after this review: the earlier ones in their order, each with the
/// word about it, then those of `new` that nobody has found before.
///
/// `new` has each ID once.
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
            state: old.state.after(now, weight),
            seen: if is_seen { commit } else { &old.seen }.clone(),
            more: word.more,
            ..old.clone()
        });
    }
    (known, new)
}
