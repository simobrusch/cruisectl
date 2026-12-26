//! Before anything is planned, somebody looks whether the story is ready.

use super::support::*;
use crate::domain::work::*;
use crate::domain::{Readiness, ReadyAnswer};

fn unclear() -> ReadyAnswer {
    ReadyAnswer {
        readiness: Readiness::Unclear("Nobody says who pays.".into()),
        questions: vec!["Who pays?".into()],
    }
}

fn too_big() -> ReadyAnswer {
    Readiness::TooBig("It is two stories.".into()).into()
}

fn judging() -> Work {
    until(queued(), Step::Readiness)
}

fn judged(work: &Work, answer: ReadyAnswer) -> Next {
    send(work, &ends(work, StepEnd::Done(Yield::Judged(answer))))
}

fn phase(next: &Next) -> Phase {
    assert_eq!(next.work.hold, None);
    next.work.phase
}

#[test]
fn a_story_is_judged_before_it_is_planned() {
    let folder = until(queued(), Step::Folder);
    let next = send(&folder, &well(&folder));
    assert_eq!(phase(&next), Phase::Doing(Step::Readiness));
    assert!(next.work.waits_for_agent());

    let work = judging();
    let next = judged(&work, Readiness::Ready.into());

    assert_eq!(phase(&next), Phase::Doing(Step::Plan));
}

#[test]
fn a_story_that_is_not_ready_is_a_question() {
    for answer in [unclear(), too_big()] {
        let next = judged(&judging(), answer.clone());

        assert_eq!(need(&next.work), &Need::NotReady(answer));
        assert_eq!((next.order, next.work.step), (None, None));
    }
}

/// Such an answer never counts as ready.
#[test]
fn a_story_of_which_nobody_knows_is_a_question() {
    let next = judged(&judging(), ReadyAnswer::default());

    assert!(matches!(need(&next.work), Need::NotChecked(_)));
}

/// Neither the story nor the check is looked at again.
#[test]
fn the_user_can_always_go_on_anyway() {
    let work = judging();
    let failed = |again| StepEnd::Failed {
        why: "the answer can't be read".into(),
        again,
    };
    let mut tried = work.clone();
    while tried.hold.is_none() {
        let event = match &tried.step {
            Some(_) => ends(&tried, failed(true)),
            None => Event::Start,
        };
        tried = send(&tried, &event).work;
    }
    let ends = |end| send(&work, &ends(&work, end)).work;
    for (asked, why) in [
        (judged(&work, unclear()).work, None),
        (tried, Some("the answer can't be read")),
        (ends(StepEnd::GaveUp("No.".into())), Some("No.")),
        (
            ends(StepEnd::Limit(LimitKind::Turns)),
            Some("the agent reached its turn limit"),
        ),
    ] {
        if let Some(why) = why {
            assert_eq!(need(&asked), &Need::NotChecked(why.into()));
        }
        let next = wish(&asked, Wish::Go);
        assert_eq!(phase(&next), Phase::Doing(Step::Plan));
    }
}

#[test]
fn a_check_that_keeps_stalling_can_be_left_out() {
    let mut work = judging();
    while work.hold.is_none() {
        let event = match &work.step {
            Some(_) => ends(&work, StepEnd::Stalled),
            None => Event::Start,
        };
        work = send(&work, &event).work;
    }

    let why = "the agent kept stalling";
    assert_eq!(need(&work), &Need::NotChecked(why.into()));
}

/// Without the check, the next step would fail for the same reason.
#[test]
fn what_the_user_has_to_repair_is_tried_again() {
    let work = judging();
    let why = "Your settings allow no agent".to_string();
    let end = StepEnd::Failed { why, again: false };
    for end in [end, StepEnd::Login("claude /login".into())] {
        let asked = send(&work, &ends(&work, end)).work;

        let next = wish(&asked, Wish::Go);

        assert_eq!(phase(&next), Phase::Doing(Step::Readiness));
    }
}

#[test]
fn an_answer_to_the_questions_goes_to_the_one_who_plans() {
    let asked = judged(&judging(), unclear()).work;

    let next = wish(&asked, Wish::SendBack("The buyer".into()));

    assert_eq!(phase(&next), Phase::Doing(Step::Plan));
    let plan = send(&next.work, &Event::Start).work;
    let told = plan.step.expect("a step").before.told;
    assert_eq!(told, [order(1, "The buyer")]);
}

/// It says nothing about whether the story is ready.
#[test]
fn a_text_during_the_check_does_not_end_it() {
    let paused = wish(&judging(), Wish::Pause).work;
    let ended = send(&paused, &ends(&paused, StepEnd::Stopped)).work;
    let looks = wish(&ended, Wish::SendBack("Only Visa".into())).work;
    let next = send(&looks, &finds(&looks, Found::NotDone));

    assert_eq!(phase(&next), Phase::Doing(Step::Readiness));
    assert_eq!(next.work.open, [order(1, "Only Visa")]);
}

#[test]
fn a_text_before_the_check_does_not_leave_it_out() {
    let folder = until(queued(), Step::Folder);
    let waiting = send(&folder, &well(&folder)).work;
    let paused = wish(&waiting, Wish::Pause).work;

    let next = wish(&paused, Wish::SendBack("Only Visa".into()));

    assert_eq!(phase(&next), Phase::Doing(Step::Readiness));
}

/// What the story says to one of them stays there.
#[test]
fn whoever_builds_never_gets_the_conversation_of_the_check() {
    let work = judging();
    let check = work.step.clone().expect("a step").before;
    assert_eq!(check.told, []);
    let check = check.conversation.expect("a conversation");
    assert!(!check.is_started);

    let plan = until(judged(&work, Readiness::Ready.into()).work, Step::Plan);
    let plan = plan.step.expect("a step").before.conversation;

    let plan = plan.expect("a conversation");
    assert_ne!(plan.id, check.id);
    assert!(!plan.is_started);
}

#[test]
fn a_check_that_was_cut_short_is_done_again() {
    let next = after_restart(&judging());
    assert_eq!(looks(&next), Step::Readiness);

    let next = send(&next.work, &finds(&next.work, Found::NotDone));

    assert_eq!(phase(&next), Phase::Doing(Step::Readiness));
}

/// If a part of it can't be read, the way begins anew, with the check.
#[test]
fn a_damaged_work_is_checked_again() {
    let mut saved = serde_json::to_value(judging()).expect("write");
    saved["open"] = "damaged".into();

    let work: Work = serde_json::from_value(saved).expect("read");

    assert_eq!(work.phase, Phase::Doing(Step::Folder));
}
