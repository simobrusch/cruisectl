//! What must be true whatever happens.

use crate::domain::work::*;
use crate::domain::{Cleanliness, cleanliness};

/// What must be true of every single step of the way.
pub fn assert_promises(before: &Work, event: &Event, next: &Next) {
    let after = &next.work;
    let context = || format!("{event:?}\nbefore {before:?}\nafter {after:?}");
    if let Some(open) = &before.step {
        let is_open = after.step.as_ref().is_some_and(|step| step.id == open.id);
        let has_ended = matches!(event,
            Event::Ended { step, .. } | Event::Found { step, .. } if *step == open.id);
        assert!(is_open || has_ended, "two steps at once: {}", context());
    }
    assert_agent_is_counted(before, event, after);
    assert_facts_are_heeded(before, event, next);
    assert_ready_waits(next);
    if *event == Event::Time {
        assert_eq!(after.hold, before.hold, "time asks: {}", context());
    }
    if let Some(Order::Do(record) | Order::LookUp(record)) = &next.order {
        assert_eq!(after.step.as_ref(), Some(record), "{}", context());
        assert_eq!(after.hold, None, "{}", context());
        assert!(!after.phase.is_over(), "{}", context());
    }
    let is_user = matches!(event, Event::User(_));
    let is_left = before.hold.is_some() && after.hold.is_none();
    assert!(
        !is_left || is_user || after.phase.is_over(),
        "{}",
        context()
    );
    let is_allowed = matches!(
        event,
        Event::User(Wish::Go | Wish::SendBack(_) | Wish::Decide { .. })
    );
    assert!(after.round >= before.round || is_allowed, "{}", context());
    assert!(after.round <= ROUNDS, "{}", context());
    assert!(after.reruns.iter().all(|reruns| reruns.times <= RERUNS));
    assert!(before.pr.is_none() || after.pr.is_some(), "{}", context());
    assert!(before.pushed.is_none() || after.pushed.is_some());
    if before.phase.is_over() {
        assert_eq!(after.phase, before.phase, "{}", context());
    }
    if after.phase == Phase::Clean && !is_user {
        assert_clean(before, event, after);
    }
}

/// An agent that may still run has its slot, whatever the work waits for.
fn assert_agent_is_counted(before: &Work, event: &Event, after: &Work) {
    let Event::Found { step, found, .. } = event else {
        return;
    };
    let is_agent = |open: &StepRecord| open.id == *step && open.step.needs_agent();
    let is_unclear = matches!(found, Found::Unclear | Found::Failed { .. });
    if is_unclear && before.step.as_ref().is_some_and(is_agent) {
        assert!(after.runs_agent(), "it may still run: {after:?}");
    }
}

/// A pull request that people read gets no fix by itself, and a work that the
/// user has taken over isn't touched.
fn assert_facts_are_heeded(before: &Work, event: &Event, next: &Next) {
    let Event::Facts(facts) = event else {
        return;
    };
    let after = &next.work;
    let is_ready = facts.pr == PrState::Ready;
    if let Some(Order::Do(record)) = &next.order {
        assert!(!is_ready || record.step == Step::ReadFolder);
    }
    if before.hold == Some(Hold::TakenOver) {
        let before = Work {
            is_ready: after.is_ready,
            is_finishing: after.is_finishing,
            ..before.clone()
        };
        assert_eq!(after, &before, "the user has it: {event:?}");
    }
    if before.phase != Phase::WithTeam && after.phase == Phase::WithTeam {
        assert_eq!(before.left_over(), None, "left behind: {before:?}");
    }
}

/// Without the user's word, people who read it see no push.
fn assert_ready_waits(next: &Next) {
    if let Some(Order::Do(record)) = &next.order {
        let work = &next.work;
        let may = !work.is_ready || work.is_finishing;
        assert!(record.step != Step::Push || may, "a push: {work:?}");
    }
}

fn assert_clean(before: &Work, event: &Event, after: &Work) {
    assert_eq!(after.open, [], "clean with an open point");
    if before.phase == Phase::Clean && before.hold == after.hold {
        return;
    }
    if after.hold.is_some() {
        return;
    }
    let Event::Facts(facts) = event else {
        panic!("only facts make it clean, not {event:?}");
    };
    let head = after.pushed.clone().expect("pushed");
    assert_eq!(cleanliness(&facts.evidence), Cleanliness::Clean(head));
    let nothing = Some(Vec::new());
    assert_eq!(
        facts.findings, nothing,
        "clean without a review that says so"
    );
    assert_eq!(facts.disputes, [], "the agent has settled it alone");
    assert!(!facts.wants_review, "nobody has seen what was rejected");
    assert_eq!(facts.weakened, []);
}

/// Steps of an agent since the user had a say, and the reviews of them.
#[derive(Default)]
pub struct Tally {
    agents: usize,
    reviews: usize,
}

impl Tally {
    /// Without the user, the agents come to an end.
    pub fn count(&mut self, before: &Work, event: &Event, next: &Next) {
        if matches!(event, Event::User(_)) && next.work != *before {
            *self = Self::default();
        }
        if let Event::Ended {
            end: StepEnd::Done(Yield::Reviewed),
            ..
        }
        | Event::Found {
            found: Found::Done(Yield::Reviewed),
            ..
        } = event
        {
            let is_review = |open: &StepRecord| open.step == Step::Review;
            self.reviews += usize::from(before.step.as_ref().is_some_and(is_review));
        }
        if let Some(Order::Do(record)) = &next.order {
            self.agents += usize::from(record.step.needs_agent());
        }
        assert!(self.reviews <= 8, "reviews without end: {before:?}");
        assert!(self.agents <= 60, "agents without end: {before:?}");
    }
}
