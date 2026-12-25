//! What a work does after the engine has ended in the middle of it.

use super::support::*;
use crate::domain::work::*;

/// The work as the next engine reads it.
fn saved(work: &Work) -> Work {
    let text = serde_json::to_string(work).expect("write");
    let read = Work::read(&work.place(), &text);
    assert_eq!(&read, work, "{text}");
    read
}

#[test]
fn a_restart_looks_before_it_repeats() {
    use Step::*;
    for step in [
        Folder, Plan, Build, Test, Commit, Inspect, Push, Open, Review, Describe,
    ] {
        let work = until(queued(), step);
        let restarted = after_restart(&saved(&work));
        assert_eq!(looks(&restarted), step);
        assert_eq!(restarted.work, work, "nothing is lost");

        let done = send(&work, &finds(&work, Found::Done(good(&work)))).work;
        assert_ne!(done.phase, Phase::Doing(step), "it isn't repeated");
    }
}

#[test]
fn a_step_that_did_not_happen_is_tried_again() {
    let work = until(queued(), Step::Commit);
    let next = send(&work, &finds(&work, Found::NotDone));
    let attempt = next.work.step.as_ref().map(|step| step.attempt);
    assert_eq!((does(&next), attempt), (Step::Commit, Some(2)));

    let build = until(queued(), Step::Build);
    let next = looked(send(&build, &finds(&build, Found::NotDone)));
    assert!(next.work.waits_for_agent(), "an agent needs a slot again");
    let again = send(&next.work, &Event::Start).work;
    assert_eq!(again.conversation, build.conversation);
}

#[test]
fn a_step_that_always_kills_the_engine_ends_with_a_question() {
    let mut work = until(queued(), Step::Test);
    for _ in 0..3 {
        work = after_restart(&saved(&work)).work;
        work = looked(send(&work, &finds(&work, Found::NotDone))).work;
    }

    let step = Step::Test;
    assert!(matches!(need(&work), Need::StepFailed { step: s, .. } if *s == step));
}

#[test]
fn a_hold_survives_a_restart() {
    let running = until(queued(), Step::Build);
    let paused = wish(&running, Wish::Pause).work;
    let taken = wish(&running, Wish::TakeOver).work;
    let inspect = until(queued(), Step::Inspect);
    let weak = StepEnd::Done(Yield::Inspected(vec![WeakId("a".into())]));
    let weakened = send(&inspect, &ends(&inspect, weak)).work;
    let asks = send(&running, &ends(&running, StepEnd::GaveUp("no".into()))).work;

    for held in [paused, taken, weakened, asks] {
        let next = after_restart(&saved(&held));
        assert_eq!(next.order, None);
        // Only that no agent runs any more is new.
        assert!(!next.work.runs_agent());
        let step = held.step.clone();
        assert_eq!(Work { step, ..next.work }, held);
    }
}

#[test]
fn a_paused_step_is_looked_up_when_the_user_goes_on() {
    let running = until(queued(), Step::Commit);
    let paused = after_restart(&wish(&running, Wish::Pause).work).work;

    assert_eq!(looks(&wish(&paused, Wish::Go)), Step::Commit);
}

#[test]
fn a_step_that_ended_with_the_engine_goes_on_afterwards() {
    for step in [Step::Build, Step::Commit] {
        let running = until(queued(), step);
        let stopped = send(&running, &ends(&running, StepEnd::Stopped));
        assert_eq!(stopped.order, None);

        assert_eq!(looks(&after_restart(&saved(&stopped.work))), step);
    }
}

#[test]
fn a_work_that_is_over_leaves_nothing_open() {
    let running = until(queued(), Step::Build);
    let dropped = wish(&running, Wish::Drop);
    assert_eq!(dropped.order, Some(Order::Stop));

    let next = after_restart(&dropped.work);
    assert_eq!(next.order, None);
    assert_eq!(next.work.step, None);
}

#[test]
fn an_unclear_answer_is_a_wait_and_later_a_question() {
    let work = until(queued(), Step::Open);
    let next = send(&work, &finds(&work, Found::Unclear));
    assert_eq!(next.order, None);

    let next = send_at(&next.work, &Event::Time, minutes(1));
    assert_eq!(looks(&next), Step::Open);
    let unclear = |work: &Work| finds(work, Found::Unclear);
    let work = looks_on(next.work, unclear, 1, 60);

    assert_eq!(need(&work), &Need::WaitedTooLong(Why::StepUnclear));
    assert_eq!(looks(&wish(&work, Wish::Go)), Step::Open);
}

#[test]
fn each_unclear_step_has_its_own_time() {
    let unclear = |work: &Work| finds(work, Found::Unclear);
    let work = looks_on(until(queued(), Step::Commit), unclear, 0, 50);
    let work = send(&work, &finds(&work, Found::Done(good(&work)))).work;
    assert_eq!(looks_on(work, unclear, 51, 70).hold, None);
}

#[test]
fn stopping_the_engine_is_no_failed_try() {
    let mut work = until(queued(), Step::Commit);
    for _ in 0..4 {
        let stopped = send(&work, &ends(&work, StepEnd::Stopped)).work;
        let looked = after_restart(&saved(&stopped)).work;
        let next = send(&looked, &finds(&looked, Found::NotDone));
        assert_eq!(does(&next), Step::Commit);
        work = next.work;
    }
}

#[test]
fn a_step_that_is_gone_leaves_no_doubt() {
    let running = until(queued(), Step::Describe);
    let sent = wish(&running, Wish::Sent).work;
    let stopped = send(&sent, &ends(&sent, StepEnd::Stopped)).work;
    let work = send(&stopped, &finds(&stopped, Found::NotDone)).work;
    assert_eq!((work.step, work.wait), (None, None));
}

/// What failed with this reason. With `again`, another look may work.
fn no_look(again: bool) -> Found {
    let why = "no login".into();
    Found::Failed { why, again }
}

fn failed(step: Step) -> Need {
    let why = "no login".into();
    Need::StepFailed { step, why }
}

/// The step may have been done before, so it is looked at again and not begun.
#[test]
fn a_look_that_can_not_work_is_a_question_at_once() {
    let work = until(queued(), Step::Open);
    let next = send(&work, &finds(&work, no_look(false)));

    assert_eq!((need(&next.work), next.order), (&failed(Step::Open), None));
    let id = |work: &Work| work.step.as_ref().map(|step| step.id);
    assert_eq!(id(&next.work), id(&work), "it stays open");
    assert_eq!(looks(&wish(&next.work, Wish::Go)), Step::Open);
}

/// Also if the user has paused it since, or the work doesn't need it any more.
#[test]
fn what_nobody_could_look_at_is_never_forgotten() {
    let work = until(queued(), Step::Open);
    let paused = wish(&work, Wish::Pause).work;
    let asked = send(&paused, &finds(&paused, no_look(false))).work;
    assert_eq!(need(&asked), &failed(Step::Open));
    let later = send(&paused, &finds(&paused, no_look(true))).work;
    assert_eq!(later.hold, Some(Hold::Paused));

    let left = StepRecord {
        is_left: true,
        ..work.step.clone().expect("a step")
    };
    let work = Work {
        step: Some(left),
        ..work
    };
    let asked = send(&work, &finds(&work, no_look(false))).work;
    assert_eq!(need(&asked), &failed(Step::Open));
    assert_eq!(looks(&wish(&asked, Wish::Go)), Step::Open);
}

#[test]
fn a_look_that_may_work_later_is_a_question_after_an_hour() {
    let unclear = |work: &Work| finds(work, no_look(true));
    let work = until(queued(), Step::Commit);
    let waiting = looks_on(work, unclear, 0, 55);
    assert_eq!(waiting.hold, None);
    let work = looks_on(waiting, unclear, 56, 61);
    assert_eq!(need(&work), &failed(Step::Commit));
}

#[test]
fn a_dropped_work_asks_nothing_about_its_last_step() {
    let dropped = wish(&until(queued(), Step::Open), Wish::Drop).work;
    for again in [true, false] {
        let next = send(&dropped, &finds(&dropped, no_look(again)));
        assert_eq!((next.work.hold, next.work.step), (None, None));
    }
}

/// The engine lost what they are, so nobody could judge the question.
#[test]
fn weakened_checks_can_be_looked_for_again() {
    let inspecting = until(queued(), Step::Inspect);
    let ids = vec![WeakId("a".into())];
    let found = StepEnd::Done(Yield::Inspected(ids.clone()));
    let held = send(&inspecting, &ends(&inspecting, found)).work;
    assert_eq!(held.hold, Some(Hold::Weakened(ids.clone())));
    let anew = |work: &Work| inspect_anew(work, &LoopRules::default(), now());

    let next = anew(&held).expect("a look");

    assert_eq!((does(&next), next.work.hold.clone()), (Step::Inspect, None));
    let again = StepEnd::Done(Yield::Inspected(ids));
    let asked = send(&next.work, &ends(&next.work, again)).work;
    assert_eq!((asked.phase, asked.hold), (held.phase, held.hold.clone()));
    for other in [Some(Hold::Paused), Some(Hold::TakenOver), None] {
        let work = Work {
            hold: other,
            ..held.clone()
        };
        assert_eq!(anew(&work), None);
    }
    // After the push GitHub is asked anew anyway.
    let checking = Work {
        phase: Phase::Checking,
        ..held
    };
    assert_eq!(anew(&checking), None);
}
