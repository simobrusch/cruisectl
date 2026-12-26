//! Steps that don't end as they should.

use super::support::*;
use crate::domain::Sha;
use crate::domain::work::*;

fn failed(again: bool) -> StepEnd {
    StepEnd::Failed {
        why: "the disk is full".into(),
        again,
    }
}

#[test]
fn giving_up_never_moves_on() {
    for step in [Step::Plan, Step::Build, Step::Test, Step::Review] {
        let work = until(queued(), step);
        let next = send(&work, &ends(&work, StepEnd::GaveUp("Can't be done".into())));

        assert_eq!(need(&next.work), &Need::GaveUp("Can't be done".into()));
        assert_eq!(next.order, None);
        assert_eq!(next.work.phase, Phase::Doing(step), "it stays where it is");
    }
}

#[test]
fn the_end_of_a_program_alone_proves_nothing() {
    for step in [Step::Plan, Step::Build, Step::Review] {
        let work = until(queued(), step);
        let next = send(&work, &ends(&work, StepEnd::Done(Yield::Nothing)));

        assert_eq!(need(&next.work), &Need::StepUnclear(step));
        assert_eq!(looks(&wish(&next.work, Wish::Go)), step);
    }
}

#[test]
fn a_step_is_tried_three_times_at_most() {
    let mut work = until(queued(), Step::Commit);
    for attempt in 2..=3 {
        let next = send(&work, &ends(&work, failed(true)));
        assert_eq!(does(&next), Step::Commit);
        work = next.work;
        assert_eq!(work.step.as_ref().map(|step| step.attempt), Some(attempt));
    }
    let work = send(&work, &ends(&work, failed(true))).work;

    let why = "the disk is full".into();
    let step = Step::Commit;
    assert_eq!(need(&work), &Need::StepFailed { step, why });
    assert_eq!(does(&wish(&work, Wish::Go)), Step::Commit);
}

#[test]
fn a_step_that_can_not_work_is_not_repeated() {
    let work = until(queued(), Step::Folder);
    let next = send(&work, &ends(&work, failed(false)));

    assert!(matches!(need(&next.work), Need::StepFailed { .. }));
}

#[test]
fn a_push_that_failed_is_looked_up_before_it_is_repeated() {
    let looked = until(queued(), Step::Push);
    let work = send(&looked, &finds(&looked, Found::NotDone)).work;
    let next = send(&work, &ends(&work, failed(true)));
    assert_eq!(next.order, None, "GitHub gets a moment");

    let next = send_at(&next.work, &Event::Time, minutes(1));
    assert_eq!(looks(&next), Step::Push);
}

/// The look only shows that nothing has arrived, not why.
#[test]
fn a_push_that_keeps_failing_is_asked_about_with_its_reason() {
    let looked = until(queued(), Step::Push);
    let mut work = send(&looked, &finds(&looked, Found::NotDone)).work;
    for _ in 0..3 {
        let failed = send(&work, &ends(&work, failed(true))).work;
        work = send(&failed, &finds(&failed, Found::NotDone)).work;
    }

    let why = "the disk is full".into();
    let step = Step::Push;
    assert_eq!(need(&work), &Need::StepFailed { step, why });
}

#[test]
fn a_stalled_agent_gets_another_try_and_then_the_user_is_asked() {
    let mut work = until(queued(), Step::Build);
    for _ in 0..2 {
        let next = looked(send(&work, &ends(&work, StepEnd::Stalled)));
        assert!(next.work.waits_for_agent());
        work = send(&next.work, &Event::Start).work;
    }
    let work = send(&work, &ends(&work, StepEnd::Stalled)).work;

    assert_eq!(need(&work), &Need::Stalled(Step::Build));
}

#[test]
fn limits_and_logins_are_questions() {
    let work = until(queued(), Step::Build);
    let limit = send(&work, &ends(&work, StepEnd::Limit(LimitKind::Time))).work;
    let login = send(&work, &ends(&work, StepEnd::Login("claude login".into()))).work;

    let (step, kind) = (Step::Build, LimitKind::Time);
    assert_eq!(need(&limit), &Need::StepLimit { step, kind });
    assert_eq!(need(&login), &Need::Login("claude login".into()));
    assert!(looked(wish(&login, Wish::Go)).work.waits_for_agent());
}

/// It can be another program than the one that the user has chosen for the story.
#[test]
fn a_login_for_the_reviewer_is_a_question_of_its_own() {
    let work = checking(queued());
    let facts = Facts {
        wants_review: true,
        ..facts(&work)
    };
    let work = until(told(&work, facts).work, Step::Review);
    let login = send(
        &work,
        &ends(&work, StepEnd::Login("opencode auth login".into())),
    )
    .work;
    let command = "opencode auth login".into();
    assert_eq!(need(&login), &Need::ReviewerLogin(command));
}

#[test]
fn a_work_that_used_too_much_asks_before_the_next_agent() {
    let spent = |seconds, micro_dollars| Spent {
        seconds,
        micro_dollars: Some(micro_dollars),
        ..Spent::default()
    };
    let cases = [
        (spent(4 * 60 * 60, 0), LimitKind::Time),
        (spent(1, 20_000_000), LimitKind::Price),
    ];
    for (spent, kind) in cases {
        let work = until(queued(), Step::Plan);
        let (step, end) = (
            work.step.as_ref().expect("a step").id,
            StepEnd::Done(good(&work)),
        );
        let work = send(&work, &Event::Ended { step, end, spent }).work;
        assert_eq!(work.spent, spent);
        assert_eq!(need(&work), &Need::WorkLimit(kind));

        let more = wish(&work, Wish::Go).work;
        assert!(more.waits_for_agent());
        assert_eq!(more.spent, spent, "what was used stays visible");
        let left = work.micro_dollars_left(&LoopRules::default());
        assert_eq!(
            more.micro_dollars_left(&LoopRules::default()),
            left + 20_000_000
        );
        assert_eq!(
            left,
            if kind == LimitKind::Price {
                0
            } else {
                20_000_000
            }
        );
    }
}

/// Our tests have run and failed.
fn red(work: &Work) -> Work {
    let work = until(work.clone(), Step::Test);
    let (tree, passed) = (last_files(&work), false);
    let end = StepEnd::Done(Yield::Tested { tree, passed });
    send(&work, &ends(&work, end)).work
}

fn gives_up(work: Work, step: Step) -> Work {
    let work = until(work, step);
    send(&work, &ends(&work, StepEnd::GaveUp("Allow it".into()))).work
}

#[test]
fn red_tests_go_back_to_the_agent_three_times_and_are_no_round() {
    let mut work = queued();
    for _ in 0..2 {
        work = red(&work);
        assert_eq!(work.phase, Phase::Doing(Step::Build));
    }
    work = red(&work);

    assert_eq!(need(&work), &Need::TestsRed);
    assert_eq!(work.round, 0);
}

/// The user may have allowed or installed what they need. An agent that gets the old
/// result would only cost money.
#[test]
fn after_red_tests_go_on_runs_them_before_another_agent() {
    let three_times = red(&red(&red(&queued())));
    let gave_up = gives_up(red(&queued()), Step::Build);
    let fix = send_back_after_a_push();
    let gave_up_later = gives_up(red(&fix), Step::Fix);
    for (work, repairs) in [
        (three_times, Step::Build),
        (gave_up, Step::Build),
        (gave_up_later, Step::Fix),
    ] {
        let next = looked(wish(&work, Wish::Go));
        assert_eq!(does(&next), Step::Test, "{:?}", work.hold);

        let passed = send(&next.work, &well(&next.work)).work;
        assert_eq!(passed.phase, Phase::Doing(Step::Commit));
        let still_red = red(&next.work);
        assert_eq!(still_red.phase, Phase::Doing(repairs));
        assert!(still_red.waits_for_agent());
    }
}

/// A work on which the agent carries out an order after the first push.
fn send_back_after_a_push() -> Work {
    let work = checking(queued());
    let work = wish(&work, Wish::SendBack("Also Amex".into())).work;
    until(work, Step::Fix)
}

/// Whatever the user has said since then, the tests are still red.
#[test]
fn an_answer_in_between_does_not_make_tests_green() {
    let limit = |work: Work| {
        let work = until(work, Step::Build);
        let end = StepEnd::Limit(LimitKind::Turns);
        let work = send(&work, &ends(&work, end)).work;
        wish(&work, Wish::Go).work
    };
    let answer = |work: Work| {
        let work = gives_up(work, Step::Build);
        wish(&work, Wish::SendBack("It is allowed now".into())).work
    };
    for say in [&limit as &dyn Fn(Work) -> Work, &answer] {
        let work = gives_up(say(red(&queued())), Step::Build);

        let next = looked(wish(&work, Wish::Go));

        assert_eq!(does(&next), Step::Test);
    }
}

/// Its files may be half done, and then they must not go out only because tests pass.
#[test]
fn without_red_tests_go_on_asks_the_agent_again() {
    let first = gives_up(queued(), Step::Build);
    let later = gives_up(send_back_after_a_push(), Step::Fix);
    let after_green = {
        let work = red(&queued());
        let work = wish(&checking(work), Wish::SendBack("Also Amex".into())).work;
        gives_up(work, Step::Fix)
    };
    for (work, step) in [
        (first, Step::Build),
        (later, Step::Fix),
        (after_green, Step::Fix),
    ] {
        let next = looked(wish(&work, Wish::Go)).work;
        assert_eq!(next.phase, Phase::Doing(step));
        assert!(next.waits_for_agent());
    }
}

#[test]
fn nothing_built_is_a_question_and_never_a_pr() {
    let work = until(queued(), Step::Commit);
    let work = send(&work, &ends(&work, StepEnd::Done(Yield::Commit(None)))).work;

    assert_eq!(need(&work), &Need::NoChange);
    let again = wish(&work, Wish::Go).work;
    assert_eq!(again.phase, Phase::Doing(Step::Build));
}

#[test]
fn weakened_checks_hold_before_the_push() {
    let work = until(queued(), Step::Inspect);
    let ids = vec![WeakId("a".into()), WeakId("b".into())];
    let end = StepEnd::Done(Yield::Inspected(ids.clone()));
    let held = send(&work, &ends(&work, end));

    assert_eq!(held.order, None);
    assert_eq!(held.work.hold, Some(Hold::Weakened(ids.clone())));
    assert_eq!(
        wish(&held.work, Wish::Go),
        Next::rest(held.work.clone()),
        "a yes needs a reason"
    );

    let one = wish(&held.work, Wish::Accept(vec![ids[0].clone()]));
    assert_eq!(one.work.hold, Some(Hold::Weakened(vec![ids[1].clone()])));
    let both = wish(&one.work, Wish::Accept(vec![ids[1].clone()]));
    assert_eq!(looks(&both), Step::Push);
}

#[test]
fn weakened_checks_sent_back_are_no_round() {
    let work = until(queued(), Step::Inspect);
    let id = WeakId("a".into());
    let end = StepEnd::Done(Yield::Inspected(vec![id.clone()]));
    let held = send(&work, &ends(&work, end)).work;
    let back = wish(&held, Wish::Undo).work;

    assert_eq!(back.phase, Phase::Doing(Step::Build));
    assert_eq!(
        back.open,
        [Open::Undo {
            id: OrderId(1),
            check: id
        }]
    );
    assert_eq!(back.round, 0);
}

#[test]
fn a_foreign_commit_and_a_closed_pr_are_questions() {
    let push = until(queued(), Step::Push);
    let work = send(&push, &finds(&push, Found::ForeignCommit)).work;
    assert_eq!(need(&work), &Need::ForeignCommit);
    assert_eq!(looks(&wish(&work, Wish::Go)), Step::Push);

    let open = until(queued(), Step::Open);
    let pr = crate::domain::fixtures::pr_id(9);
    let work = send(&open, &finds(&open, Found::ClosedPr(pr.clone()))).work;
    assert_eq!(need(&work), &Need::PrClosed(pr));
    assert_eq!(looks(&wish(&work, Wish::Go)), Step::Open);
}

#[test]
fn a_push_of_another_commit_proves_nothing() {
    let work = until(queued(), Step::Push);
    let other = Found::Done(Yield::Pushed(Sha("other".into())));
    let work = send(&work, &finds(&work, other)).work;

    assert_eq!(need(&work), &Need::StepUnclear(Step::Push));
    assert_eq!(work.pushed, None);
}
