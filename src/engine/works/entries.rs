//! What to write down about a work after something has happened.

use jiff::Timestamp;
use serde_json::json;
use uuid::Uuid;

use super::drive::{Mail, Outcome, Said};
use crate::domain::weakened::Agreed;
use crate::domain::work::{CheckWord, Event, Found, Hold, Phase, Spent, Step, WeakId, Wish, Work};
use crate::store::{Beside, Note, NoteKind, StepLine, StepPart, StepResult, StoryCheck};

/// The version of the notes about accepted checks.
pub(super) const ACCEPTED: u32 = 1;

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
    if outcome.story.is_some() {
        beside.told.clone_from(&outcome.story);
    }
    if outcome.weakened.is_some() {
        beside.weakened.clone_from(&outcome.weakened);
    }
    if outcome.checked.is_some() {
        let check = beside.check.take().unwrap_or_default();
        beside.check = Some(StoryCheck {
            story: outcome.checked.clone(),
            word: None,
            ..check
        });
    }
    beside
}

/// With the login that the user goes on as, if they were asked about that.
pub(super) fn with_login(beside: Beside, before: &Work, event: Option<&Event>) -> Beside {
    let mut beside = beside;
    if let Some(Event::User(Wish::GoAs { me, seen })) = event
        && before.may_change_login(*seen)
    {
        beside.act_for(me);
    }
    beside
}

/// With what the user said when they were asked whether the story is ready.
pub(super) fn with_word(
    beside: Beside,
    before: &Work,
    event: Option<&Event>,
    after: &Work,
    at: Timestamp,
) -> Beside {
    let mut beside = beside;
    let is_wanted = event == Some(&Event::User(Wish::CheckAgain)) && before != after;
    let is_check = after.phase == Phase::Doing(Step::Readiness);
    if is_check && (is_wanted || before.phase != after.phase) {
        // Another check begins, which has nothing to do with the last one.
        beside.check = None;
    }
    if let Some(word) = event.and_then(|event| CheckWord::of(before, event, after, at)) {
        beside.check.get_or_insert_default().word = Some(word);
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

/// The checks that the user accepts with this, and why. Those that the work didn't ask
/// about aren't accepted.
pub(super) fn agreed(before: &Work, mail: &Mail, at: Timestamp) -> Option<(Vec<WeakId>, Agreed)> {
    let (Some(Hold::Weakened(weak)), Event::User(Wish::Accept(ids)), Said::Reason(reason)) =
        (&before.hold, &mail.event, &mail.said)
    else {
        return None;
    };
    let ids = weak.iter().filter(|id| ids.contains(id));
    let reason = reason.clone();
    Some((ids.cloned().collect(), Agreed { reason, at }))
}

/// They stay when the change is long gone from the files, so that nobody is asked twice.
pub(super) fn accepted(checks: &[WeakId], agreed: &Agreed) -> Vec<(NoteKind, Note)> {
    let notes = checks.iter().map(|WeakId(id)| Note {
        id: id.clone(),
        version: ACCEPTED,
        json: json!({ "reason": agreed.reason, "at": agreed.at }),
    });
    notes.map(|note| (NoteKind::Accepted, note)).collect()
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
