//! Works that must not hang, ask for nothing or do too much.

use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{Check, CheckState, Gap};

fn commits_nothing(work: Work) -> Next {
    let commit = until(work, Step::Commit);
    send(&commit, &ends(&commit, StepEnd::Done(Yield::Commit(None))))
}

/// Takes the work over while this step runs, and hands it back.
fn handed_back(work: &Work) -> Next {
    let taken = wish(work, Wish::TakeOver).work;
    let taken = send(&taken, &ends(&taken, StepEnd::Stopped)).work;
    hand_back(&taken)
}

#[test]
fn a_commit_that_nobody_reviewed_gets_its_review() {
    let review = until(queued(), Step::Review);
    let back = handed_back(&review);
    let back = if back
        .work
        .step
        .as_ref()
        .is_some_and(|step| step.step == Step::Review)
    {
        send(&back.work, &finds(&back.work, Found::NotDone))
    } else {
        back
    };
    let mut work = commits_nothing(back.work).work;
    if work.phase == Phase::Checking {
        let missing = Facts {
            findings: None,
            ..facts(&work)
        };
        work = told(&work, missing).work;
    }
    assert_eq!(work.phase, Phase::Doing(Step::Review));
}

#[test]
fn going_on_settles_a_wish_that_needed_no_change() {
    let work = checking(queued());
    let tree = last_files(&work);
    let work = wish(&work, Wish::SendBack("Use the old form".into())).work;
    let work = until(work, Step::Fix);
    let work = send(&work, &ends(&work, StepEnd::Done(files(tree)))).work;
    assert!(matches!(need(&work), Need::NoProgress { .. }));

    let work = commits_nothing(wish(&work, Wish::Go).work).work;
    let next = told(&work, facts(&work));
    assert_eq!(next.work.phase, Phase::Doing(Step::Describe));
}

#[test]
fn time_alone_never_asks() {
    let work = checking(queued());
    let night = send_at(&work, &Event::Time, minutes(9 * 60)).work;
    assert_eq!(night.hold, None);
}

#[test]
fn a_stop_in_the_evening_is_no_question_in_the_morning() {
    let running = until(queued(), Step::Commit);
    let stopped = send(&running, &ends(&running, StepEnd::Stopped)).work;
    let next = send_at(&stopped, &Event::Time, minutes(9 * 60));
    assert_eq!(looks(&next), Step::Commit);
}

#[test]
fn a_check_that_never_ends_is_reported_although_github_fails_at_times() {
    let mut work = checking(queued());
    for minute in 0..=370 {
        let mut facts = with_checks(&work, vec![check("e2e", CheckState::Running)]);
        if minute % 50 == 0 {
            facts = super::support::facts(&work);
            facts.evidence.gaps = vec![Gap::SourceFailed("checks".into())];
        }
        let event = Event::Facts(Box::new(facts));
        work = send_at(&work, &event, minutes(minute)).work;
    }
    assert_eq!(need(&work), &Need::WaitedTooLong(Why::ChecksRunning));
}

fn conflicting(work: &Work) -> Facts {
    let mut facts = facts(work);
    facts.evidence.conflict = Some(true);
    facts
}

#[test]
fn a_fix_of_what_a_merge_broke_is_a_round() {
    let work = told(&checking(queued()), conflicting(&checking(queued()))).work;
    let work = until(work, Step::Test);
    let tree = last_files(&work);
    let red = StepEnd::Done(Yield::Tested {
        tree,
        passed: false,
    });
    let work = send(&work, &ends(&work, red)).work;
    assert_eq!((work.phase, work.round), (Phase::Doing(Step::Fix), 1));
}

#[test]
fn a_question_after_a_merge_does_not_make_its_fix_free() {
    let work = told(&checking(queued()), conflicting(&checking(queued()))).work;
    let work = until(work, Step::Test);
    let why = StepEnd::Failed {
        why: "no space".into(),
        again: false,
    };
    let work = send(&work, &ends(&work, why)).work;
    let work = looked(wish(&work, Wish::Go)).work;
    let tree = last_files(&work);
    let passed = false;
    let red = StepEnd::Done(Yield::Tested { tree, passed });
    assert_eq!(send(&work, &ends(&work, red)).work.round, 1);
}

#[test]
fn main_is_merged_five_times_at_most() {
    let mut work = checking(queued());
    for _ in 0..5 {
        let next = told(&work, conflicting(&work));
        assert_eq!(does(&next), Step::MergeMain);
        work = checking(next.work);
    }
    let next = told(&work, conflicting(&work));
    assert_eq!(next.order, None);
    assert!(next.work.hold.is_some());
}

#[test]
fn a_text_after_sending_waits_for_the_step_that_still_runs() {
    let work = until(checking_round(), Step::Fix);
    let sent = wish(&work, Wish::Sent).work;
    let next = wish(&sent, Wish::SendBack("Use the old form".into()));
    assert_eq!(looks(&next), Step::Fix, "two agents in one folder");
    let id = next.work.step.as_ref().map(|step| step.id);
    assert_eq!(id, work.step.as_ref().map(|step| step.id));

    let next = looked(send(&next.work, &finds(&next.work, Found::NotDone)));
    assert!(next.work.waits_for_agent());
    let wish = order(1, "Use the old form");
    assert_eq!(next.work.open, [wish], "lint comes with the next facts");
}

/// Waits for an agent for its first fix.
fn checking_round() -> Work {
    let work = checking(queued());
    told(&work, failing(&work, "lint", "bad")).work
}

#[test]
fn handing_back_waits_for_a_step_that_is_still_open() {
    let work = until(queued(), Step::Build);
    let taken = wish(&work, Wish::TakeOver).work;
    let back = hand_back(&taken);
    assert_eq!(looks(&back), Step::Build);
    let next = send(&back.work, &finds(&back.work, Found::NotDone));
    assert_eq!(does(&next), Step::Test);
}

#[test]
fn a_run_that_was_started_during_a_take_over_counts() {
    let work = checking(queued());
    let cancelled = Check {
        run: Some(7),
        ..check("e2e", CheckState::Cancelled)
    };
    let work = told(&work, with_checks(&work, vec![cancelled])).work;
    let work = send(&work, &finds(&work, Found::NotDone)).work;
    let back = handed_back(&work);
    let work = send(&back.work, &finds(&back.work, Found::Done(Yield::Nothing))).work;

    assert_eq!(work.reruns.len(), 1);
    assert_eq!(work.phase, Phase::Doing(Step::Test));
}

#[test]
fn a_step_that_the_user_stopped_has_not_failed() {
    let mut work = until(queued(), Step::Commit);
    for _ in 0..4 {
        let paused = wish(&work, Wish::Pause).work;
        let paused = send(&paused, &ends(&paused, StepEnd::Stopped)).work;
        let looked = wish(&paused, Wish::Go).work;
        let next = send(&looked, &finds(&looked, Found::NotDone));
        assert_eq!(does(&next), Step::Commit);
        work = next.work;
    }
}

#[test]
fn a_conflict_keeps_the_failures_beside_it() {
    let work = checking(queued());
    let mut both = failing(&work, "lint", "bad");
    both.evidence.conflict = Some(true);
    let work = told(&work, both).work;
    let end = Yield::MergedMain(Merged::Conflict {
        files: vec!["a.rs".into()],
        tree: Tree("in conflict".into()),
    });
    let work = send(&work, &ends(&work, StepEnd::Done(end))).work;
    let work = checking(work);

    let again = told(&work, failing(&work, "lint", "bad")).work;
    assert!(matches!(need(&again), Need::NoProgress { .. }));
}

#[test]
fn github_is_read_again_before_new_rounds() {
    let work = Work {
        round: 3,
        ..checking(queued())
    };
    let used = told(&work, failing(&work, "lint", "bad")).work;
    let more = wish(&used, Wish::Go).work;
    assert_eq!((more.phase, more.round), (Phase::Checking, 0));
    let clean = told(&more, facts(&more)).work;
    assert_eq!(clean.phase, Phase::Doing(Step::Describe));
}

#[test]
fn a_taken_over_work_is_not_ended_by_a_merge() {
    let work = wish(&checking(queued()), Wish::TakeOver).work;
    let merged = Facts {
        pr: PrState::Merged,
        ..facts(&work)
    };
    assert_eq!(told(&work, merged.clone()).work, work);

    let back = commits_nothing(hand_back(&work).work).work;
    assert_eq!(told(&back, merged).work.phase, Phase::Merged);
}
