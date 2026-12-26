//! A pull request that people read.

use super::judge_tests::until_clean;
use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{CheckState, Sha};

#[test]
fn the_loop_never_fixes_by_itself_what_the_team_has() {
    let clean = until_clean(&checking(queued()));
    let sent = wish(&clean, Wish::Sent).work;
    let late = || failing(&sent, "ready check", "bad");
    let asked = told(&sent, late()).work;
    let open = vec![open_check("ready check")];
    assert_eq!(need(&asked), &Need::NotCleanWithTeam(open));

    let left = wish(&asked, Wish::Go).work;
    assert_eq!((left.phase, &left.hold), (Phase::WithTeam, &None));
    assert_eq!(told(&left, late()).work.hold, None, "it asks only once");
    let other = told(&left, failing(&left, "lint", "bad")).work;
    assert!(matches!(need(&other), Need::NotCleanWithTeam(_)));

    let back = wish(&asked, Wish::SendBack("Please fix it".into())).work;
    assert_eq!(back.phase, Phase::Doing(Step::Fix));
    assert_eq!(back.open.len(), 2);
}

#[test]
fn with_the_team_only_new_points_are_asked_about() {
    let work = Work {
        phase: Phase::WithTeam,
        ..checking(queued())
    };
    let lint = failing(&work, "lint", "bad");
    let work = wish(&told(&work, lint.clone()).work, Wish::Go).work;
    let mut both = lint;
    both.evidence.checks.push(check("test", CheckState::Failed));
    // A colleague has pushed.
    both.evidence.head = Sha("theirs".into());
    let asked = told(&work, both).work;

    let open = vec![open_check("test")];
    assert_eq!(need(&asked), &Need::NotCleanWithTeam(open));
}

pub fn ready(facts: Facts) -> Facts {
    let pr = PrState::Ready;
    Facts { pr, ..facts }
}

#[test]
fn a_pr_that_somebody_marked_as_ready_is_with_the_team() {
    let work = checking(queued());
    let good = told(&work, ready(facts(&work)));
    assert_eq!((good.work.phase, good.order), (Phase::WithTeam, None));

    let bad = told(&work, ready(failing(&work, "lint", "bad")));
    assert_eq!(bad.order, None, "no fix by itself");
    let open = vec![open_check("lint")];
    assert_eq!(need(&bad.work), &Need::NotCleanWithTeam(open));
}

#[test]
fn a_fix_stops_when_the_pr_becomes_ready() {
    let work = checking(queued());
    let bad = failing(&work, "lint", "bad");
    let fixing = until(told(&work, bad.clone()).work, Step::Fix);
    let stopped = told(&fixing, ready(bad.clone()));
    assert_eq!(stopped.order, Some(Order::Stop));
    assert_eq!(stopped.work.phase, Phase::WithTeam);

    let work = send(&stopped.work, &ends(&stopped.work, StepEnd::Stopped)).work;
    let look = send_at(&work, &Event::Time, minutes(1));
    assert_eq!(looks(&look), Step::Fix, "what it did isn't lost");
    let work = send(&look.work, &finds(&look.work, Found::NotDone)).work;
    assert_eq!((work.phase, &work.step), (Phase::WithTeam, &None));
    let asked = told(&work, ready(bad)).work;
    assert!(matches!(need(&asked), Need::NotCleanWithTeam(_)));
}

#[test]
fn what_the_user_sends_back_from_the_team_is_fixed_once() {
    let work = checking(queued());
    let bad = ready(failing(&work, "lint", "bad"));
    let asked = told(&work, bad.clone()).work;
    let back = wish(&asked, Wish::SendBack("Please fix it".into())).work;
    assert_eq!(told(&back, bad).work, back, "the user wants this fix");

    let pushed = checking(back);
    let next = told(&pushed, ready(failing(&pushed, "lint", "other")));
    assert_eq!((next.work.phase, next.order), (Phase::WithTeam, None));
}

/// The user sends this back, with a conflict in it. Returns the merge of the main branch.
fn sent_back_with_a_conflict() -> Work {
    let work = checking(queued());
    let mut bad = ready(failing(&work, "lint", "bad"));
    bad.evidence.conflict = Some(true);
    let asked = told(&work, bad).work;
    let back = wish(&asked, Wish::SendBack("Please fix it".into()));
    assert_eq!(does(&back), Step::MergeMain);
    assert_eq!((back.work.round, back.work.counts.merges), (0, 1));
    back.work
}

/// The team can have it only once the rest is done, so this goes the same way.
#[test]
fn a_conflict_is_also_merged_first_if_the_user_wants_the_rest() {
    let work = Work {
        open: vec![Open::Conflict(vec![]), order(1, "rename x")],
        ..until_clean(&checking(queued()))
    };
    let asked = told(&work, ready(facts(&work))).work;
    assert!(matches!(need(&asked), Need::NotFinished { .. }));
    assert_eq!(does(&wish(&asked, Wish::Go)), Step::MergeMain);
}

/// As long as the merge hasn't begun, there is nothing in the folder that an agent could solve.
#[test]
fn a_conflict_is_merged_before_the_agent_gets_an_order() {
    let wished = order(1, "Please fix it");
    let work = sent_back_with_a_conflict();
    let ends = |merged| {
        send(
            &work,
            &ends(&work, StepEnd::Done(Yield::MergedMain(merged))),
        )
        .work
    };

    let files = vec!["src/card.rs".to_owned()];
    let both = Merged::Conflict {
        files: files.clone(),
        tree: Tree("in conflict".into()),
    };
    let work_with = |first: Option<Open>| -> Vec<Open> {
        let mut open: Vec<Open> = first.into_iter().collect();
        open.extend([open_check("lint"), wished.clone()]);
        open
    };
    let fix = ends(both);
    assert_eq!((fix.phase, fix.round), (Phase::Doing(Step::Fix), 1));
    assert_eq!(fix.open, work_with(Some(Open::Conflict(files))));

    // Without this, the order would wait until the merge is pushed, and the team has it
    // again by then.
    let done = ends(Merged::Done {
        commit: Sha("merge".into()),
        tree: Tree("merged".into()),
    });
    assert_eq!((done.phase, done.round), (Phase::Doing(Step::Fix), 1));
    assert_eq!(done.open, work_with(None));
    let fixed = until(done, Step::Push);
    assert_eq!(fixed.hold, None);

    // Git doesn't see it, but the order can be carried out all the same.
    let nothing = ends(Merged::Nothing);
    assert_eq!(nothing.phase, Phase::Doing(Step::Fix));
    assert!(nothing.open.contains(&wished));
}
