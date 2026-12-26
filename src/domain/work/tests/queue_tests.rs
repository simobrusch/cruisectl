//! Which work gets an agent next.

use uuid::Uuid;

use super::support::*;
use crate::domain::fixtures::at;
use crate::domain::work::*;

fn named(nth: u128, work: Work) -> Work {
    Work {
        id: WorkId(Uuid::from_u128(nth)),
        ..work
    }
}

fn id(nth: u128) -> WorkId {
    WorkId(Uuid::from_u128(nth))
}

/// Waits for an agent for its fix.
fn wants_fix() -> Work {
    let work = checking(queued());
    told(&work, failing(&work, "lint", "bad")).work
}

fn with_team() -> Work {
    Work {
        phase: Phase::WithTeam,
        ..checking(queued())
    }
}

fn starts(works: &[Work], order: &[WorkId]) -> Vec<WorkId> {
    may_start(works, order, &LoopLimits::default(), |_, _| "one program")
}

#[test]
fn old_works_come_first() {
    let works = [
        named(1, queued()),
        named(2, wants_fix()),
        named(3, queued()),
    ];
    assert_eq!(starts(&works, &[id(3), id(1)]), [id(2), id(3)]);
}

#[test]
fn new_works_start_in_the_order_of_the_user() {
    let works: Vec<Work> = (1..=4).map(|nth| named(nth, queued())).collect();
    assert_eq!(starts(&works, &[id(4), id(2)]), [id(4), id(2)]);
    assert_eq!(starts(&works, &[]), [id(1), id(2)]);
    assert_eq!(starts(&works, &[id(9), id(3)]), [id(3), id(1)]);
}

#[test]
fn the_work_that_waited_longest_goes_first() {
    let since = |nth, second| Work {
        since: at(second),
        ..named(nth, wants_fix())
    };
    let works = [since(1, 9), since(2, 3), since(3, 5)];
    assert_eq!(starts(&works, &[]), [id(2), id(3)]);
}

#[test]
fn only_steps_with_an_agent_take_a_slot() {
    let build = until(queued(), Step::Build);
    let works = [
        named(1, build.clone()),
        named(2, checking(queued())),
        named(3, queued()),
        named(4, queued()),
    ];
    assert_eq!(starts(&works, &[]), [id(3)]);

    let full = [
        named(1, build.clone()),
        named(2, build),
        named(3, wants_fix()),
    ];
    assert_eq!(starts(&full, &[]), [] as [WorkId; 0]);
}

#[test]
fn a_work_between_two_agents_keeps_new_ones_out() {
    // Both need an agent again as soon as their tests have ended.
    let works = [
        named(1, until(queued(), Step::Folder)),
        named(2, until(queued(), Step::Test)),
        named(3, queued()),
    ];
    assert_eq!(starts(&works, &[]), [] as [WorkId; 0]);
}

#[test]
fn two_waiting_prs_hold_new_works() {
    let works = [
        named(1, with_team()),
        named(2, with_team()),
        named(3, queued()),
        named(4, wants_fix()),
    ];
    assert_eq!(starts(&works, &[]), [id(4)], "those under way go on");
    assert_eq!(starts(&works[1..], &[]), [id(4), id(3)]);
}

#[test]
fn held_works_neither_start_nor_take_a_slot() {
    let paused = |work: Work| {
        let work = wish(&work, Wish::Pause).work;
        match work.step {
            Some(_) => send(&work, &ends(&work, StepEnd::Stopped)).work,
            None => work,
        }
    };
    let works = [
        named(1, paused(until(queued(), Step::Build))),
        named(2, paused(queued())),
        named(3, paused(wants_fix())),
        named(4, queued()),
        named(5, queued()),
    ];
    assert_eq!(starts(&works, &[]), [id(4), id(5)]);
}

fn limited(work: &Work) -> Work {
    let until = Some(minutes(90));
    send(work, &ends(work, StepEnd::UsageLimit { until })).work
}

/// Nobody knows how long that lasts, and no other work needs GitHub for its next steps.
#[test]
fn a_review_that_waits_for_github_holds_up_no_other_work() {
    let work = until(queued(), Step::Review);
    let away = send(&work, &ends(&work, StepEnd::Unreachable)).work;
    let limits = LoopLimits {
        agents: 1,
        ..LoopLimits::default()
    };
    let starts = |first: &Work| {
        let works = [named(1, first.clone()), named(2, queued())];
        may_start(&works, &[], &limits, |_, _| "a")
    };
    assert_eq!(starts(&work), []);
    assert_eq!(starts(&away), [id(2)]);
    let due = send_at(&away, &Event::Time, minutes(5)).work;
    assert_eq!(starts(&due), [id(1)], "it comes before new ones");
}

#[test]
fn no_new_work_starts_with_a_program_that_reached_its_limit() {
    let writer = named(1, limited(&until(queued(), Step::Build)));
    let reviewer = named(1, limited(&until(queued(), Step::Review)));
    let new = [named(2, queued()), named(3, queued())];
    // Another program reviews, and the third work uses that one for all.
    let program = |work: &Work, step| match step {
        Step::Review => "b",
        _ if work.id == id(3) => "b",
        _ => "a",
    };
    let starts = |first: Work| {
        let works = [vec![first], new.to_vec()].concat();
        may_start(&works, &[], &LoopLimits::default(), program)
    };
    assert_eq!(starts(writer), [id(3)]);
    assert_eq!(starts(reviewer), [] as [WorkId; 0], "all need a review");
}

#[test]
fn an_agent_that_is_being_stopped_keeps_its_slot() {
    let sent = |nth| {
        let work = until(wants_fix(), Step::Fix);
        named(nth, wish(&work, Wish::Sent).work)
    };
    assert!(sent(1).runs_agent());
    let works = [sent(1), named(2, wants_fix()), named(3, wants_fix())];
    assert_eq!(starts(&works, &[]).len(), 1);
}
