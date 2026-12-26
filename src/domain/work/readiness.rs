//! The check whether a story is ready, which comes before anybody plans it.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::text::limit;
use super::{Event, Hold, Need, OrderId, Step, Wish, Work};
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

/// Whether the user is asked if the story is ready. Unless they want another check, this one
/// is over.
pub(super) fn is_asked(work: &Work) -> bool {
    question_of(work).is_some()
}

fn question_of(work: &Work) -> Option<&Need> {
    match &work.hold {
        Some(Hold::Needs(need @ (Need::NotReady(_) | Need::NotChecked(_)))) => Some(need),
        _ => None,
    }
}

/// What the user said when they were asked whether the story is ready.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckWord {
    /// What they were asked.
    pub question: Need,
    /// Their answer for the agent. Without one, they said to go on anyway.
    pub answer: Option<OrderId>,
    pub at: Timestamp,
}

impl CheckWord {
    /// `None` if the user wasn't asked, or if this doesn't answer it. `after` is the work
    /// that came of it.
    pub fn of(before: &Work, event: &Event, after: &Work, at: Timestamp) -> Option<Self> {
        let question = question_of(before)?.clone();
        let answer = match event {
            Event::User(Wish::Go) => None,
            Event::User(Wish::SendBack(_)) => Some(before.next_order),
            _ => return None,
        };
        (!is_asked(after)).then_some(Self {
            question,
            answer,
            at,
        })
    }
}
