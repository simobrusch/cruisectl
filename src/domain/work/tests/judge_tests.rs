//! What the state of the pull request leads to.

use jiff::SignedDuration;

use super::support::*;
use crate::domain::checks::tests::check;
use crate::domain::work::*;
use crate::domain::{Check, CheckState, Gap, Sha};

fn of_run(run: u64, attempt: u32, state: CheckState) -> Check {
    Check {
        run: Some(run),
        attempt: Some(attempt),
        workflow_id: Some(run),
        ..check(&format!("check {run}"), state)
    }
}

#[test]
fn a_clean_commit_is_clean() {
    let work = checking(queued());
    assert_eq!(judge(&work, &facts(&work)), Verdict::Clean);
}

#[test]
fn one_fix_takes_all_open_points() {
    let work = checking(queued());
    let mut facts = with_checks(
        &work,
        vec![
            check("lint", CheckState::Failed),
            check("test", CheckState::TimedOut),
        ],
    );
    facts.evidence.ai_remarks = vec![remark("r1")];
    facts.findings = Some(vec![FindingId("f1".into())]);

    let open = vec![
        open_check("lint"),
        open_check("test"),
        Open::Remark(remark("r1").id),
        Open::Finding(FindingId("f1".into())),
    ];
    assert_eq!(judge(&work, &facts), Verdict::Fix(open.clone()));
    let next = told(&work, facts);
    assert_eq!(next.work.open, open);
    assert_eq!(next.work.phase, Phase::Doing(Step::Fix));
    assert_eq!(next.work.round, 1);
}

#[test]
fn a_running_check_delays_the_fix() {
    let work = checking(queued());
    let checks = vec![
        check("lint", CheckState::Failed),
        check("test", CheckState::Running),
    ];
    let next = told(&work, with_checks(&work, checks));

    assert_eq!(next.order, None);
    assert_eq!(next.work.phase, Phase::Checking);
    let why = next.work.wait.map(|wait| wait.why);
    assert_eq!(why, Some(Why::ChecksRunning));
}

#[test]
fn a_conflict_does_not_wait_for_checks() {
    let work = checking(queued());
    let mut facts = with_checks(&work, vec![check("test", CheckState::Running)]);
    facts.evidence.conflict = Some(true);

    assert_eq!(does(&told(&work, facts)), Step::MergeMain);
}

#[test]
fn weakened_checks_come_before_everything() {
    let work = checking(queued());
    let mut facts = failing(&work, "lint", "bad");
    facts.evidence.conflict = Some(true);
    facts.weakened = vec![WeakId("a".into())];
    let next = told(&work, facts);

    assert_eq!(
        next.work.hold,
        Some(Hold::Weakened(vec![WeakId("a".into())]))
    );
    let accepted = wish(&next.work, Wish::Accept(vec![WeakId("a".into())])).work;
    assert_eq!((accepted.phase, accepted.hold), (Phase::Checking, None));
}

#[test]
fn facts_about_another_commit_say_nothing() {
    let work = checking(queued());
    let mut facts = failing(&work, "lint", "bad");
    facts.evidence.head = Sha("older".into());

    assert_eq!(judge(&work, &facts), Verdict::Wait(Why::OtherHead));
}

#[test]
fn a_commit_without_our_review_is_never_clean() {
    let work = checking(queued());
    let facts = Facts {
        findings: None,
        ..facts(&work)
    };
    assert_eq!(judge(&work, &facts), Verdict::Wait(Why::OwnReview));
}

#[test]
fn findings_do_not_prove_that_this_commit_was_reviewed() {
    let work = Work {
        reviewed: Some(Sha("older".into())),
        ..checking(queued())
    };
    assert_eq!(judge(&work, &facts(&work)), Verdict::Review);
    let next = told(&work, facts(&work)).work;
    assert_eq!(next.phase, Phase::Doing(Step::Review));
}

/// Starts the run again and shows it cancelled at the next attempt.
fn rerun(work: &Work, attempt: u32) -> Next {
    let facts = with_checks(work, vec![of_run(7, attempt, CheckState::Cancelled)]);
    let next = told(work, facts);
    match next.work.phase {
        Phase::Doing(step @ Step::Rerun { .. }) => {
            assert_eq!(step, Step::Rerun { run: 7, attempt });
            let started = send(&next.work, &finds(&next.work, Found::NotDone));
            assert_eq!(does(&started), step);
            let work = started.work;
            send(&work, &ends(&work, StepEnd::Done(Yield::Nothing)))
        }
        _ => next,
    }
}

#[test]
fn a_cancelled_run_is_started_twice_at_most() {
    let work = checking(queued());
    let once = rerun(&work, 1).work;
    assert_eq!(once.phase, Phase::Checking);
    let twice = rerun(&once, 2).work;
    assert_eq!(twice.reruns.len(), 1);
    assert_eq!(twice.reruns[0].times, 2);

    let asks = rerun(&twice, 3).work;
    assert_eq!(need(&asks), &Need::RerunsUsed { run: 7 });
    assert_eq!(asks.round, 0, "that was no round");

    let more = wish(&asks, Wish::Go).work;
    assert_eq!(rerun(&more, 3).work.reruns[0].times, 1);
}

#[test]
fn a_rerun_that_github_does_not_show_yet_is_not_started_again() {
    let work = checking(queued());
    let once = rerun(&work, 1).work;
    let old = with_checks(&once, vec![of_run(7, 1, CheckState::Cancelled)]);

    assert_eq!(judge(&once, &old), Verdict::Wait(Why::ChecksRunning));
}

#[test]
fn a_cancelled_run_goes_before_the_fix() {
    let work = checking(queued());
    let checks = vec![
        check("lint", CheckState::Failed),
        of_run(7, 1, CheckState::Cancelled),
    ];
    let facts = with_checks(&work, checks);
    assert_eq!(judge(&work, &facts), Verdict::Rerun { run: 7, attempt: 1 });

    let used = Work {
        reruns: vec![Reruns {
            run: 7,
            times: 2,
            attempt: 0,
        }],
        ..work
    };
    assert_eq!(judge(&used, &facts), Verdict::Fix(vec![open_check("lint")]));
}

#[test]
fn a_check_that_no_agent_can_help_with_is_for_the_user() {
    let work = checking(queued());
    let lost = Check {
        run: None,
        ..check("old ci", CheckState::Cancelled)
    };
    let waiting = check("deploy", CheckState::ActionRequired);

    for (check, name) in [(lost, "old ci"), (waiting, "deploy")] {
        let facts = with_checks(&work, vec![check]);
        let need = Need::CheckNeedsYou(name.into());
        assert_eq!(judge(&work, &facts), Verdict::Ask(need));
    }
}

#[test]
fn doubts_that_only_a_person_can_clear_are_a_question() {
    let work = checking(queued());
    let mut facts = facts(&work);
    facts.evidence.gaps = vec![Gap::ChecksNotReadable];

    let need = Need::Unproven(vec![Gap::ChecksNotReadable]);
    assert_eq!(judge(&work, &facts), Verdict::Ask(need));
}

#[test]
fn ci_that_does_not_start_is_no_failure() {
    let work = checking(queued());
    let mut facts = facts(&work);
    facts.evidence.checks = Vec::new();
    assert_eq!(judge(&work, &facts), Verdict::Wait(Why::ChecksStarting));

    facts.since_push = SignedDuration::from_mins(10);
    assert_eq!(judge(&work, &facts), Verdict::Wait(Why::ChecksDown));

    let broken = with_checks(&work, vec![check("ci", CheckState::StartupFailure)]);
    assert_eq!(judge(&work, &broken), Verdict::Wait(Why::ChecksDown));
}

#[test]
fn a_real_failure_does_not_wait_for_ci_that_does_not_start() {
    let work = checking(queued());
    let checks = vec![
        check("ci", CheckState::StartupFailure),
        check("lint", CheckState::Failed),
    ];
    let facts = with_checks(&work, checks);
    assert_eq!(judge(&work, &facts), Verdict::Fix(vec![open_check("lint")]));
}

#[test]
fn a_wish_of_the_user_is_never_forgotten() {
    let work = checking(queued());
    let wished = Work {
        open: vec![order(1, "Use the old form"), open_check("lint")],
        ..work
    };

    let verdict = judge(&wished, &facts(&wished));
    assert_eq!(verdict, Verdict::Fix(vec![order(1, "Use the old form")]));
}

#[test]
fn a_clean_pr_that_stops_being_clean_is_fixed() {
    let work = checking(queued());
    let described = until_clean(&work);
    assert_eq!(described.phase, Phase::Clean);
    let same = told(&described, facts(&described));
    assert_eq!(same, Next::rest(described.clone()));

    let next = told(&described, failing(&described, "lint", "bad"));
    assert_eq!(next.work.phase, Phase::Doing(Step::Fix));
}

pub fn until_clean(work: &Work) -> Work {
    let work = told(work, facts(work)).work;
    assert_eq!(work.phase, Phase::Doing(Step::Describe));
    let work = checking(work);
    told(&work, facts(&work)).work
}

#[test]
fn a_merge_ends_the_work() {
    let work = until_clean(&checking(queued()));
    let sent = wish(&work, Wish::Sent).work;
    assert_eq!(sent.phase, Phase::WithTeam);
    let is = |pr| Facts { pr, ..facts(&work) };

    assert_eq!(told(&sent, is(PrState::Merged)).work.phase, Phase::Merged);
    assert_eq!(told(&sent, is(PrState::Closed)).work.phase, Phase::Dropped);
    let closed = told(&work, is(PrState::Closed)).work;
    assert!(matches!(need(&closed), Need::PrClosed(_)), "nobody has it");
}

#[test]
fn a_merge_while_a_step_runs_stops_it() {
    let work = told(&checking(queued()), facts(&checking(queued()))).work;
    let merged = Facts {
        pr: PrState::Merged,
        ..facts(&work)
    };
    let next = told(&work, merged);

    assert_eq!(next.work.phase, Phase::Merged);
    assert_eq!(next.order, Some(Order::Stop));
}

#[test]
fn after_three_rounds_a_failure_is_a_question() {
    let work = Work {
        round: 3,
        ..checking(queued())
    };
    let need = Need::RoundsUsed(vec![open_check("lint")]);
    let facts = failing(&work, "lint", "bad");
    assert_eq!(judge(&work, &facts), Verdict::Ask(need));
}
