//! What to write down about a work after something has happened.

use jiff::Timestamp;
use uuid::Uuid;

use super::drive::Outcome;
use crate::domain::work::{Event, Found, Spent, Work};
use crate::store::{Beside, StepLine, StepPart, StepResult};

/// With what the step has told besides its end.
pub(super) fn learned(beside: &Beside, outcome: Option<&Outcome>) -> Beside {
    let mut beside = beside.clone();
    let Some(outcome) = outcome else {
        return beside;
    };
    if let Some((conversation, price)) = outcome.price {
        beside.set_price(conversation, price);
    }
    if outcome.run.is_some() {
        beside.last_run.clone_from(&outcome.run);
    }
    beside
}

/// What to add about the steps between these two states of a work.
pub(super) fn lines(
    before: &Work,
    event: Option<&Event>,
    after: &Work,
    at: Timestamp,
) -> Vec<StepLine> {
    let id = |work: &Work| work.step.as_ref().map(|record| record.id);
    if id(before) == id(after) {
        return Vec::new();
    }
    let ended = id(before).map(|step| {
        let (result, spent) = result_of(step, event);
        let part = StepPart::Ended { result, spent, at };
        StepLine { step, part }
    });
    let began = after.step.clone().map(|record| StepLine {
        step: record.id,
        part: StepPart::Began(Box::new(record)),
    });
    ended.into_iter().chain(began).collect()
}

fn result_of(id: Uuid, event: Option<&Event>) -> (StepResult, Option<Spent>) {
    match event {
        Some(Event::Ended { step, end, spent }) if *step == id => {
            (StepResult::Said(end.clone()), Some(*spent))
        }
        Some(Event::Found { step, found, spent }) if *step == id => {
            let result = match found {
                Found::Done(result) => StepResult::Seen(result.clone()),
                Found::NotDone => StepResult::NotDone,
                Found::ForeignCommit => StepResult::ForeignCommit,
                Found::ClosedPr(pr) => StepResult::ClosedPr(pr.clone()),
                Found::Unclear | Found::Failed { .. } => StepResult::Unknown,
            };
            (result, *spent)
        }
        _ => (StepResult::Unknown, None),
    }
}
