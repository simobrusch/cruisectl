//! Rounds, and how the loop notices that they lead nowhere.

use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{CheckState, Sha};

/// Another failure in each round, and a fix that was pushed.
fn fixed(work: &Work, nth: u8) -> Work {
    let next = told(work, failing(work, &format!("check {nth}"), "bad"));
    assert_eq!(next.work.phase, Phase::Doing(Step::Fix));
    checking(next.work)
}

fn after_rounds(rounds: u8) -> Work {
    (1..=rounds).fold(checking(queued()), |work, nth| fixed(&work, nth))
}

/// The fix ends with these files.
fn ends_with(work: &Work, tree: &Tree) -> Work {
    let work = until(work.clone(), Step::Fix);
    send(
        &work,
        &ends(&work, StepEnd::Done(super::support::files(tree.clone()))),
    )
    .work
}

#[test]
fn the_fourth_round_is_never_started() {
    let work = after_rounds(3);
    assert_eq!(work.round, 3);
    let next = told(&work, failing(&work, "check 4", "bad"));

    assert_eq!(next.order, None);
    let open = vec![open_check("check 4")];
    assert_eq!(need(&next.work), &Need::RoundsUsed(open.clone()));

    let more = wish(&next.work, Wish::Go).work;
    assert_eq!((more.phase, more.round), (Phase::Checking, 0));
    let more = told(&more, failing(&more, "check 4", "bad")).work;
    assert_eq!(more.phase, Phase::Doing(Step::Fix));
    assert_eq!((more.round, more.open), (1, open));
}

#[test]
fn the_same_failure_twice_stops() {
    let work = checking(queued());
    let error = |line| format!("src/card.rs:{line}:5: expected 3, got 4");
    let next = told(&work, failing(&work, "test", &error(10)));
    let work = checking(next.work);
    let next = told(&work, failing(&work, "test", &error(12)));

    let open = vec![open_check("test")];
    let sign = Standstill::SameFailure;
    assert_eq!(need(&next.work), &Need::NoProgress { sign, open });
    let more = wish(&next.work, Wish::Go).work;
    assert_eq!((more.phase, more.round), (Phase::Doing(Step::Fix), 1));
}

#[test]
fn another_failure_of_the_same_check_is_progress() {
    let work = checking(queued());
    let next = told(&work, failing(&work, "test", "expected 3, got 4"));
    let work = checking(next.work);
    let next = told(&work, failing(&work, "test", "expected 3, got 5"));

    assert_eq!(next.work.phase, Phase::Doing(Step::Fix));
}

#[test]
fn an_old_tree_stops() {
    let first = checking(queued());
    let tree = last_files(&first);
    let second = fixed(&first, 1);
    let fixing = told(&second, failing(&second, "check 2", "bad")).work;
    let work = ends_with(&fixing, &tree);

    let open = vec![open_check("check 2")];
    let sign = Standstill::OldTree;
    assert_eq!(need(&work), &Need::NoProgress { sign, open });
    assert_eq!(does(&wish(&work, Wish::Go)), Step::Test);
}

#[test]
fn a_fix_that_changed_nothing_stops() {
    let work = checking(queued());
    let tree = last_files(&work);
    let fixing = told(&work, failing(&work, "lint", "bad")).work;
    let stopped = ends_with(&fixing, &tree);
    assert!(matches!(
        need(&stopped),
        Need::NoProgress {
            sign: Standstill::NothingChanged,
            ..
        }
    ));

    // Maybe the agent only rejected comments. Then GitHub's word counts again.
    let testing = wish(&stopped, Wish::Go).work;
    let commit = until(testing, Step::Commit);
    let end = StepEnd::Done(Yield::Commit(None));
    let work = send(&commit, &ends(&commit, end)).work;
    assert_eq!((work.phase, &work.hold), (Phase::Checking, &None));
}

/// The merge of main ends like this.
fn merged(work: &Work, merged: Merged) -> Next {
    let mut facts = failing(work, "lint", "bad");
    facts.evidence.conflict = Some(true);
    let work = told(work, facts).work;
    send(
        &work,
        &ends(&work, StepEnd::Done(Yield::MergedMain(merged))),
    )
}

#[test]
fn a_merge_without_conflicts_is_no_round() {
    let work = after_rounds(3);
    let done = Merged::Done {
        commit: Sha("merge".into()),
        tree: Tree("merged".into()),
    };
    let next = merged(&work, done);
    assert_eq!(does(&next), Step::Test);
    assert_eq!(next.work.round, 3);

    let commit = until(next.work, Step::Commit);
    let end = StepEnd::Done(Yield::Commit(None));
    let next = send(&commit, &ends(&commit, end));
    assert_eq!(does(&next), Step::Inspect, "the merge has to be pushed");
}

fn conflict(files: &[String]) -> Merged {
    let (files, tree) = (files.to_vec(), Tree("in conflict".into()));
    Merged::Conflict { files, tree }
}

#[test]
fn a_real_conflict_is_a_round_with_all_other_points() {
    let files = vec!["src/card.rs".to_owned()];
    let work = checking(queued());
    let next = merged(&work, conflict(&files));

    assert_eq!(next.work.phase, Phase::Doing(Step::Fix));
    assert_eq!(next.work.round, 1);
    let open = [Open::Conflict(files.clone()), open_check("lint")];
    assert_eq!(next.work.open, open);

    let used = merged(&after_rounds(3), conflict(&files)).work;
    assert_eq!(need(&used), &Need::RoundsUsed(open.to_vec()));
    let more = wish(&used, Wish::Go).work;
    let mut facts = super::support::facts(&more);
    facts.evidence.conflict = Some(true);
    assert_eq!(does(&told(&more, facts)), Step::MergeMain);
}

#[test]
fn a_conflict_that_git_does_not_see_is_a_question() {
    let next = merged(&checking(queued()), Merged::Nothing);
    assert_eq!(need(&next.work), &Need::ConflictUnclear);
    let work = wish(&next.work, Wish::Go).work;
    assert_eq!(work.phase, Phase::Checking);
}

#[test]
fn an_outage_is_no_round() {
    let work = after_rounds(3);
    let facts = with_checks(&work, vec![check("ci", CheckState::StartupFailure)]);
    let down = Event::Facts(Box::new(facts));
    let work = looks_on(work, |_| down.clone(), 0, 59);

    assert_eq!((work.round, &work.hold), (3, &None));
    let late = send_at(&work, &down, minutes(60)).work;
    assert_eq!(need(&late), &Need::WaitedTooLong(Why::ChecksDown));
    assert_eq!(late.round, 3);
}
