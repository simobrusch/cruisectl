//! What steps use up, and the conversations of their agents.

use super::support::*;
use crate::domain::work::*;

fn found(work: &Work, found: Found, spent: Option<Spent>) -> Event {
    let step = work.step.as_ref().expect("a step").id;
    Event::Found { step, found, spent }
}

fn priced(micro_dollars: u64) -> Spent {
    Spent {
        seconds: 60,
        turns: Some(3),
        micro_dollars: Some(micro_dollars),
        ..Spent::default()
    }
}

#[test]
fn what_a_look_finds_costs_too() {
    let work = until(queued(), Step::Build);
    let next = send(&work, &found(&work, Found::NotDone, Some(priced(5)))).work;
    assert_eq!(next.spent.micro_dollars, Some(5));
    assert!(next.spent.is_price_complete);
}

#[test]
fn without_a_word_the_time_counts_and_the_price_is_unknown() {
    let work = until(queued(), Step::Build);
    let event = found(&work, Found::NotDone, None);
    let after = |minute| send_at(&work, &event, minutes(minute)).work.spent;
    assert_eq!(after(7).seconds, 7 * 60);
    assert!(!after(7).is_price_complete);
    assert_eq!(after(600).seconds, 60 * 60, "it slept most of the night");
    assert_eq!(after(-9).seconds, 0);
    let rules = LoopRules {
        step_seconds: 600,
        ..LoopRules::default()
    };
    let next = next(&work, &event, &rules, minutes(600)).work;
    assert_eq!(next.spent.seconds, 600, "no step may take longer");

    let test = until(queued(), Step::Test);
    let event = found(&test, Found::NotDone, None);
    let spent = send_at(&test, &event, minutes(7)).work.spent;
    assert_eq!((spent.seconds, spent.is_price_complete), (7 * 60, true));

    let looked = until(queued(), Step::Push);
    let event = found(&looked, Found::NotDone, None);
    let spent = send_at(&looked, &event, minutes(7)).work.spent;
    assert_eq!(spent, looked.spent, "nothing had begun");
}

#[test]
fn a_step_is_counted_once() {
    let work = until(queued(), Step::Build);
    let step = work.step.as_ref().expect("a step").id;
    let end = StepEnd::Stopped;
    let spent = priced(5);
    let work = send(&work, &Event::Ended { step, end, spent }).work;
    let work = send(&work, &found(&work, Found::Unclear, Some(priced(5)))).work;
    let work = send(&work, &found(&work, Found::NotDone, None)).work;
    assert_eq!(work.spent, spent);
}

fn conversation(work: &Work) -> Conversation {
    let record = work.step.as_ref().expect("a step");
    record.before.conversation.expect("a conversation")
}

fn again(work: &Work, spent: Spent) -> Work {
    let end = StepEnd::Stalled;
    let step = work.step.as_ref().expect("a step").id;
    let work = send(work, &Event::Ended { step, end, spent }).work;
    send(&work, &Event::Start).work
}

#[test]
fn a_conversation_that_never_began_gets_a_new_id() {
    let work = until(queued(), Step::Plan);
    assert!(!conversation(&work).is_started);
    let second = again(&work, Spent::default());
    assert_ne!(conversation(&second).id, conversation(&work).id);
    assert!(!conversation(&second).is_started);
}

#[test]
fn a_conversation_with_a_turn_goes_on() {
    let work = until(queued(), Step::Plan);
    let id = conversation(&work).id;
    let is_started = true;
    let known = Conversation { id, is_started };
    assert_eq!(conversation(&again(&work, priced(1))), known);
    assert_eq!(conversation(&until(work.clone(), Step::Build)), known);

    let asks = send(&work, &ends(&work, StepEnd::GaveUp("Which form?".into()))).work;
    let answered = wish(&asks, Wish::SendBack("The old one".into())).work;
    assert_eq!(conversation(&until(answered, Step::Plan)), known);
}

#[test]
fn a_price_that_nobody_told_makes_the_sum_a_lower_limit() {
    let work = until(queued(), Step::Build);
    let step = work.step.as_ref().expect("a step").id;
    let end = StepEnd::Stopped;
    let spent = Spent {
        seconds: 60,
        ..Spent::default()
    };
    let after = send(&work, &Event::Ended { step, end, spent }).work;
    assert!(!after.spent.is_price_complete);

    let test = until(queued(), Step::Test);
    let after = send(&test, &well(&test)).work;
    assert_eq!(after.spent.is_price_complete, test.spent.is_price_complete);
}
