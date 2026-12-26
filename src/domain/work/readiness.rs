//! The check whether a story is ready, which comes before anybody plans it.

use super::text::limit;
use super::{Hold, Need, Step, Work};
use crate::domain::{Readiness, ReadyAnswer};

/// The question that an answer of the check leads to, if there is one.
pub(super) fn question(answer: &ReadyAnswer) -> Option<Need> {
    match answer.readiness {
        Readiness::Ready => None,
        Readiness::Unknown => Some(Need::NotChecked("the agent couldn't tell".into())),
        Readiness::Unclear(_) | Readiness::TooBig(_) => Some(Need::NotReady(answer.clone())),
    }
}

/// The question after a step that came to nothing. The work can go on without the check, so
/// that has a question of its own, which says so.
pub(super) fn without_check(step: Step, need: Need) -> Need {
    if step != Step::Readiness {
        return need;
    }
    match need {
        Need::StepFailed { why, .. } | Need::GaveUp(why) => Need::NotChecked(why),
        Need::Stalled(_) => Need::NotChecked("the agent kept stalling".into()),
        Need::StepLimit { kind, .. } => {
            Need::NotChecked(format!("the agent reached its {} limit", limit(kind)))
        }
        other => other,
    }
}

/// Whether the user is asked if the story is ready. Whatever they say, the check is over.
pub(super) fn is_asked(work: &Work) -> bool {
    matches!(
        work.hold,
        Some(Hold::Needs(Need::NotReady(_) | Need::NotChecked(_)))
    )
}
