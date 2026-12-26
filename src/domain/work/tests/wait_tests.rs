//! Waits, and a clock that jumps.

use jiff::Timestamp;

use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{CheckState, Gap};

fn at_limit(until_time: Option<Timestamp>) -> Work {
    let work = until(queued(), Step::Build);
    let end = StepEnd::UsageLimit { until: until_time };
    send(&work, &ends(&work, end)).work
}

#[test]
fn a_usage_limit_frees_the_slot() {
    let running = until(queued(), Step::Build);
    assert!(running.runs_agent());
    let work = at_limit(Some(minutes(90)));
    assert!(!work.runs_agent());
    assert!(!work.waits_for_agent());
    assert_eq!(work.hold, None);

    let early = send_at(&work, &Event::Time, minutes(89));
    assert_eq!(early, Next::rest(work.clone()));
    assert_eq!(send(&work, &Event::Start), Next::rest(work.clone()));
    let late = looked(send_at(&work, &Event::Time, minutes(90))).work;
    assert!(late.waits_for_agent());
    assert_eq!(late.phase, Phase::Doing(Step::Build));
}

#[test]
fn a_usage_limit_without_a_sensible_end_is_a_question() {
    let in_a_month = minutes(30 * 24 * 60);
    for until in [None, Some(in_a_month), Some(Timestamp::MAX)] {
        assert_eq!(need(&at_limit(until)), &Need::UsageLimit);
    }
}

#[test]
fn a_usage_limit_that_comes_at_once_again_ends_with_a_question() {
    let mut work = until(queued(), Step::Build);
    for _ in 0..2 {
        let end = StepEnd::UsageLimit { until: Some(now()) };
        let next = send(&work, &ends(&work, end));
        work = send(&next.work, &Event::Time).work;
        work = until(work, Step::Build);
    }
    let end = StepEnd::UsageLimit { until: Some(now()) };
    let work = send(&work, &ends(&work, end)).work;

    assert_eq!(need(&work), &Need::UsageLimit);
}

fn reviewing() -> Work {
    let work = checking(queued());
    let facts = Facts {
        wants_review: true,
        ..facts(&work)
    };
    until(told(&work, facts).work, Step::Review)
}

/// The review begins again whenever a look is due, and GitHub never answers.
fn keeps_away(mut work: Work, from: i64, to: i64) -> Work {
    for time in from..=to {
        let event = match &work.step {
            Some(_) if work.runs_agent() => ends(&work, StepEnd::Unreachable),
            // Before an agent goes on, somebody looks at its folder.
            Some(_) => well(&work),
            None if work.waits_for_agent() => Event::Start,
            None => Event::Time,
        };
        work = send_at(&work, &event, minutes(time)).work;
    }
    work
}

#[test]
fn a_review_gives_its_place_back_while_github_is_away() {
    let running = reviewing();
    let work = send(&running, &ends(&running, StepEnd::Unreachable)).work;
    assert!(running.runs_agent() && !work.runs_agent() && !work.waits_for_agent());
    assert_eq!((work.phase, &work.hold), (running.phase, &None));
    assert_eq!(work.wait.map(|wait| wait.why), Some(Why::Unreachable));
    assert_eq!(work.counts.failed, 0, "it is no failed try");
    assert_eq!(work.counts.reviews, running.counts.reviews);

    let early = send_at(&work, &Event::Time, minutes(4));
    assert_eq!(early, Next::rest(work.clone()));
    let due = send_at(&work, &Event::Time, minutes(5));
    assert_eq!(due.order, None);
    assert!(due.work.waits_for_agent());
    let again = send(&due.work, &Event::Start);
    assert_eq!(does(&again), Step::Review);
}

#[test]
fn a_review_waits_an_hour_for_github_at_most() {
    let work = keeps_away(reviewing(), 0, 55);
    assert_eq!(work.hold, None);
    let late = keeps_away(work, 56, 70);
    assert_eq!(need(&late), &Need::WaitedTooLong(Why::Unreachable));

    let again = wish(&late, Wish::Go).work;
    assert_eq!((again.phase, &again.hold), (late.phase, &None));
    let again = keeps_away(again, 71, 125);
    assert_eq!(again.hold, None, "the user allowed as much again");
}

fn fixing() -> Work {
    let work = checking(queued());
    until(told(&work, failing(&work, "lint", "bad")).work, Step::Fix)
}

/// Otherwise a second outage would be a question at once.
#[test]
fn an_agent_that_ran_ends_the_outage() {
    for (work, end) in [
        (reviewing(), StepEnd::Done(Yield::Reviewed)),
        (reviewing(), StepEnd::Stalled),
        (fixing(), StepEnd::Done(files(Tree("fixed".into())))),
        (fixing(), StepEnd::Stalled),
    ] {
        let mut work = keeps_away(work, 0, 40);
        for time in 41.. {
            if work.runs_agent() {
                break;
            }
            let event = match &work.step {
                Some(_) => well(&work),
                None if work.waits_for_agent() => Event::Start,
                None => Event::Time,
            };
            work = send_at(&work, &event, minutes(time)).work;
        }
        assert_eq!(work.waited.len(), 1);
        let work = send_at(&work, &ends(&work, end), minutes(50)).work;
        assert_eq!(work.waited, []);
    }
}

fn unread(work: &Work) -> Event {
    let mut unread = facts(work);
    unread.evidence.gaps = vec![Gap::SourceFailed("checks".into())];
    Event::Facts(Box::new(unread))
}

fn down(work: &Work) -> Event {
    let down = with_checks(work, vec![check("ci", CheckState::StartupFailure)]);
    Event::Facts(Box::new(down))
}

fn running(work: &Work) -> Event {
    let running = with_checks(work, vec![check("e2e", CheckState::Running)]);
    Event::Facts(Box::new(running))
}

#[test]
fn github_that_is_never_reached_is_a_question() {
    let work = looks_on(checking(queued()), unread, 0, 59);
    assert_eq!(work.hold, None);
    let late = looks_on(work, unread, 60, 60);
    assert_eq!(need(&late), &Need::WaitedTooLong(Why::Unreachable));

    let again = wish(&late, Wish::Go).work;
    assert_eq!((again.phase, &again.hold), (Phase::Checking, &None));
    let again = looks_on(again, unread, 61, 120);
    assert_eq!(again.hold, None, "the user allowed as much again");
}

#[test]
fn an_outage_that_changes_its_face_is_still_one() {
    let work = looks_on(checking(queued()), unread, 0, 20);
    let work = looks_on(work, down, 21, 40);
    let work = looks_on(work, unread, 41, 60);

    assert_eq!(need(&work), &Need::WaitedTooLong(Why::Unreachable));
}

#[test]
fn a_long_check_gets_more_time_than_an_outage() {
    let work = looks_on(checking(queued()), running, 0, 359);
    assert_eq!(work.hold, None);
    let late = looks_on(work, running, 360, 360);
    assert_eq!(need(&late), &Need::WaitedTooLong(Why::ChecksRunning));
}

#[test]
fn a_check_that_starts_after_another_has_its_own_time() {
    let work = looks_on(checking(queued()), running, 0, 300);
    let pending = |work: &Work| {
        let mut facts = facts(work);
        facts.findings = None;
        Event::Facts(Box::new(facts))
    };
    let work = looks_on(work, pending, 301, 301);
    let work = looks_on(work, running, 302, 600);
    assert_eq!(work.hold, None);
}

#[test]
fn the_time_in_which_the_computer_slept_does_not_count() {
    for event in [unread, down] {
        let work = looks_on(checking(queued()), event, 0, 59);
        let morning = looks_on(work, event, 600, 600);
        assert_eq!(morning.hold, None);
        let still = looks_on(morning, event, 601, 601);
        assert!(matches!(need(&still), Need::WaitedTooLong(_)));
    }
}

#[test]
fn time_asks_for_a_new_look_when_one_is_due() {
    let work = looks_on(checking(queued()), running, 0, 0);
    let soon = send_at(&work, &Event::Time, minutes(4));
    assert_eq!(soon.order, None);
    for minute in [5, 600, -1] {
        let due = send_at(&work, &Event::Time, minutes(minute));
        assert_eq!(due.order, Some(Order::ReadFacts));
        assert_eq!(due.work, work);
    }
}

#[test]
fn a_clock_that_is_set_back_does_not_make_a_wait_endless() {
    let work = looks_on(checking(queued()), unread, 0, 30);
    let work = looks_on(work, unread, -10_000, -9_971);
    assert_eq!(work.hold, None);
    let late = looks_on(work, unread, -9_970, -9_969);
    assert!(matches!(need(&late), Need::WaitedTooLong(_)));

    // Nobody knows any more when the limit ends, so another try tells.
    let limited = at_limit(Some(minutes(90)));
    let back = looked(send_at(&limited, &Event::Time, minutes(-100_000))).work;
    assert!(back.waits_for_agent());
}

#[test]
fn a_wait_for_a_slot_has_no_end() {
    let work = until(queued(), Step::Folder);
    let work = send(&work, &well(&work)).work;
    let late = send_at(&work, &Event::Time, Timestamp::MAX);
    assert_eq!(late, Next::rest(work));
}

#[test]
fn a_running_check_does_not_hide_that_a_review_stays_away() {
    let pending = |work: &Work| {
        let mut facts = facts(work);
        facts.findings = None;
        Event::Facts(Box::new(facts))
    };
    let work = looks_on(checking(queued()), pending, 0, 40);
    let work = looks_on(work, running, 41, 42);
    let work = looks_on(work, pending, 43, 63);
    assert_eq!(need(&work), &Need::WaitedTooLong(Why::OwnReview));
}

#[test]
fn looks_that_are_twenty_minutes_apart_are_enough() {
    let look = |work: Work, nth: i64| send_at(&work, &unread(&work), minutes(nth * 20)).work;
    let work = (0..3).fold(checking(queued()), look);
    assert_eq!(work.hold, None);
    let work = look(work, 3);
    assert_eq!(need(&work), &Need::WaitedTooLong(Why::Unreachable));
}
