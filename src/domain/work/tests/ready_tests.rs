//! A pull request that somebody marks as ready while something is left to do.

use super::judge_tests::until_clean;
use super::support::*;
use super::team_tests::ready;
use crate::domain::work::*;

fn is_ready(work: &Work) -> Next {
    told(work, ready(facts(work)))
}

fn rename() -> Wish {
    Wish::SendBack("rename x".into())
}

/// Fixes what the user sent back.
fn renaming() -> Work {
    until(wish(&checking(queued()), rename()).work, Step::Fix)
}

fn asks_about(work: &Work, part: &str) {
    let text = need(work).to_string();
    assert!(text.contains(part), "{text}");
}

#[test]
fn an_open_wish_is_a_question_and_its_fix_may_end() {
    let work = renaming();
    let asked = is_ready(&work);
    assert_eq!(asked.order, None, "the fix goes on");
    asks_about(&asked.work, "rename x");

    let ended = send(&asked.work, &well(&asked.work)).work;
    assert_eq!(ended.hold, asked.work.hold);
    assert_eq!(ended.phase, Phase::Doing(Step::Test));
}

#[test]
fn a_change_that_is_not_pushed_is_a_question_in_every_step() {
    for step in [Step::Test, Step::Commit, Step::Inspect] {
        let work = until(renaming(), step);
        let asked = is_ready(&work).work;
        assert!(asked.hold.is_some(), "{step:?}");
        assert_eq!(asked.phase, Phase::Doing(step));
    }
}

#[test]
fn a_commit_of_the_user_is_named() {
    let taken = wish(&checking(queued()), Wish::TakeOver).work;
    let taken = is_ready(&taken).work;
    assert_eq!(taken.hold, Some(Hold::TakenOver));

    let work = until(hand_back(&taken).work, Step::Inspect);
    let commit = work.head.clone().expect("a commit").0;
    asks_about(&is_ready(&work).work, &commit);
    // Without new facts it is still known before the push.
    let next = send(&work, &well(&work));
    assert_eq!(next.order, None);
    asks_about(&next.work, &commit);
}

#[test]
fn a_hold_stays_when_the_pr_becomes_ready() {
    let work = wish(&until(renaming(), Step::Push), Wish::Pause).work;
    let held = is_ready(&work).work;
    assert_eq!(held.hold, Some(Hold::Paused));

    let looked = wish(&held, Wish::Go).work;
    let next = send(&looked, &finds(&looked, Found::NotDone));
    assert_eq!(next.order, None, "people read it by now");
    assert!(next.work.hold.is_some());
}

#[test]
fn going_on_finishes_it_and_then_the_team_has_it() {
    let asked = is_ready(&renaming()).work;
    let asked = send(&asked, &well(&asked)).work;
    let work = wish(&asked, Wish::Go).work;
    let work = until(work, Step::Review);
    assert_eq!(work.pushed, work.head);
    assert_eq!(is_ready(&work).work, work);
    let next = is_ready(&checking(work));
    assert_eq!((next.work.phase, next.work.hold), (Phase::WithTeam, None));
}

#[test]
fn leaving_it_drops_the_wish_and_keeps_the_commit() {
    let work = until(renaming(), Step::Inspect);
    let asked = is_ready(&work).work;
    let left = wish(&asked, Wish::Sent).work;
    assert_eq!((left.phase, &left.hold), (Phase::WithTeam, &None));
    assert_eq!(left.open, []);
    assert_ne!(left.head, left.pushed);
    let left = send(&left, &ends(&left, StepEnd::Done(good(&left)))).work;
    assert_eq!(is_ready(&left).work, left, "it asks only once");
}

#[test]
fn a_wish_that_waits_in_checking_is_a_question() {
    let work = Work {
        open: vec![order(1, "rename x")],
        ..until_clean(&checking(queued()))
    };
    let asked = is_ready(&work).work;
    asks_about(&asked, "rename x");
    let more = wish(&asked, Wish::Go).work;
    assert_eq!(more.phase, Phase::Doing(Step::Fix));
    let left = wish(&asked, Wish::Sent).work;
    assert_eq!((left.phase, left.open), (Phase::WithTeam, vec![]));
}

#[test]
fn sending_it_with_an_open_wish_asks_once() {
    let work = Work {
        open: vec![order(1, "rename x")],
        ..until_clean(&checking(queued()))
    };
    let asked = wish(&work, Wish::Sent).work;
    asks_about(&asked, "rename x");
    assert_eq!(wish(&asked, Wish::Sent).work.phase, Phase::WithTeam);
}

#[test]
fn sending_it_does_not_accept_weakened_checks() {
    let work = until(renaming(), Step::Inspect);
    let weak = vec![WeakId("a".into())];
    let held = send(&work, &ends(&work, StepEnd::Done(Yield::Inspected(weak)))).work;
    let asked = wish(&held, Wish::Sent).work;
    assert!(matches!(need(&asked), Need::NotFinished { .. }));
    assert_eq!(does(&wish(&asked, Wish::Go)), Step::Inspect);
}
