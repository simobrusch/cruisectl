//! What the agent says about its points, and orders that are settled.

use super::support::*;
use crate::domain::work::*;
use crate::domain::{AiRemark, Answered, Sha};

const REASON: &str = "It is meant so";

fn commented() -> Work {
    let work = checking(queued());
    until(told(&work, comments(&work)).work, Step::Fix)
}

fn finding() -> FindingId {
    FindingId("f".into())
}

fn points() -> [Open; 2] {
    [Open::Remark(remark("r").id), Open::Finding(finding())]
}

fn comments(work: &Work) -> Facts {
    let mut facts = facts(work);
    facts.evidence.ai_remarks = vec![remark("r")];
    facts.findings = Some(vec![finding()]);
    facts
}

/// The fix changes no file and answers these points.
fn answered(work: &Work, points: &[Open], reason: &str) -> Work {
    let answer = |point: &Open| Answer {
        point: point.clone(),
        how: Settled::Rejected(reason.into()),
    };
    let files = Yield::Files {
        tree: last_files(work),
        answers: points.iter().map(answer).collect(),
    };
    send(work, &ends(work, StepEnd::Done(files))).work
}

fn commits_nothing(work: Work) -> Work {
    let work = until(work, Step::Commit);
    send(&work, &ends(&work, StepEnd::Done(Yield::Commit(None)))).work
}

#[test]
fn a_fix_that_rejects_all_comments_is_progress() {
    let work = answered(&commented(), &points(), REASON);
    assert_eq!((work.phase, &work.hold), (Phase::Doing(Step::Test), &None));
    let visible: Vec<Open> = work.rejected.iter().map(|old| old.point.clone()).collect();
    assert_eq!(visible, points());

    // The reason isn't with the comment on GitHub yet.
    let work = commits_nothing(work);
    let mut waiting = facts(&work);
    waiting.evidence.ai_remarks = vec![remark("r")];
    let late = told(&work, waiting).work;
    assert_eq!(late.wait.map(|wait| wait.why), Some(Why::Answers));
    let mut facts = facts(&work);
    facts.evidence.ai_remarks = vec![AiRemark {
        answer: Some(Answered::Rejected(REASON.into())),
        ..remark("r")
    }];
    assert_eq!(told(&late, facts).work.phase, Phase::Doing(Step::Describe));
}

#[test]
fn a_comment_without_a_real_reason_stays_open() {
    let work = commented();
    let open = points();
    for (points, reason) in [(&open[..1], REASON), (&open[..], " \u{200b}\n")] {
        let stopped = answered(&work, points, reason);
        assert!(matches!(
            need(&stopped),
            Need::NoProgress {
                sign: Standstill::NothingChanged,
                ..
            }
        ));
    }
}

#[test]
fn only_comments_that_the_agent_was_told_about_can_be_rejected() {
    let work = checking(queued());
    let work = until(told(&work, failing(&work, "lint", "bad")).work, Step::Fix);
    let points = [open_check("lint"), points()[0].clone()];
    let stopped = answered(&work, &points, REASON);
    assert_eq!(stopped.rejected, []);
    assert!(matches!(need(&stopped), Need::NoProgress { .. }));
}

#[test]
fn a_claim_that_all_is_fixed_changes_nothing() {
    let work = commented();
    let fixed = |point| Answer {
        point,
        how: Settled::Fixed,
    };
    let files = Yield::Files {
        tree: last_files(&work),
        answers: points().map(fixed).to_vec(),
    };
    let stopped = send(&work, &ends(&work, StepEnd::Done(files))).work;
    assert!(matches!(need(&stopped), Need::NoProgress { .. }));
}

#[test]
fn a_wish_beside_rejected_comments_stays_open() {
    let work = checking(queued());
    let wished = order(1, "Use the old form");
    let work = Work {
        open: vec![wished.clone()],
        ..work
    };
    let work = until(told(&work, comments(&work)).work, Step::Fix);
    assert_eq!(answered(&work, &points(), REASON).open, [wished]);
}

/// A late weakened check that the agent has to undo, after a round.
fn undoing() -> Work {
    let work = checking(queued());
    let work = checking(told(&work, failing(&work, "lint", "bad")).work);
    let weakened = Facts {
        weakened: vec![WeakId("w".into())],
        ..facts(&work)
    };
    let held = told(&work, weakened).work;
    until(wish(&held, Wish::Undo).work, Step::Fix)
}

#[test]
fn an_undo_that_restores_the_files_has_its_own_words_and_is_settled() {
    let work = undoing();
    let before = work.past[0].tree.clone();
    let work = send(&work, &ends(&work, StepEnd::Done(files(before)))).work;
    let sign = Standstill::Undone;
    let open = vec![Open::Undo {
        id: OrderId(1),
        check: WeakId("w".into()),
    }];
    assert_eq!(need(&work), &Need::NoProgress { sign, open });

    let more = wish(&work, Wish::Go).work;
    assert_eq!((more.phase, more.open), (Phase::Doing(Step::Test), vec![]));
}

#[test]
fn going_on_settles_only_what_the_agent_was_told() {
    let work = checking(queued());
    let tree = last_files(&work);
    let work = until(wish(&work, Wish::SendBack("One".into())).work, Step::Fix);
    let paused = wish(&work, Wish::Pause).work;
    let two = wish(&paused, Wish::SendBack("Two".into())).work;
    let done = send(&two, &finds(&two, Found::Done(files(tree)))).work;
    let more = wish(&done, Wish::Go).work;
    assert_eq!(more.open, [order(2, "Two")]);
}

#[test]
fn a_review_that_got_lost_is_done_again() {
    let missing = |work: &Work| {
        let findings = None;
        Event::Facts(Box::new(Facts {
            findings,
            ..facts(work)
        }))
    };
    let work = looks_on(checking(queued()), missing, 0, 60);
    assert_eq!(need(&work), &Need::WaitedTooLong(Why::OwnReview));
    let again = wish(&work, Wish::Go).work;
    assert_eq!(again.phase, Phase::Doing(Step::Review));
}

#[test]
fn a_review_reads_what_was_pushed() {
    // A merge of main that the tests didn't like is only here.
    let work = Work {
        head: Some(Sha("local".into())),
        reviewed: None,
        ..checking(queued())
    };
    let missing = Facts {
        findings: None,
        ..facts(&work)
    };
    let work = until(told(&work, missing).work, Step::Review);
    let record = work.step.as_ref().expect("a review");
    assert_eq!(record.before.head, work.pushed);
    let work = send(&work, &well(&work)).work;
    assert_eq!(work.reviewed, work.pushed);
}

#[test]
fn a_review_after_an_unreadable_commit_is_not_repeated() {
    let work = Work {
        head: None,
        reviewed: None,
        ..until(queued(), Step::Review)
    };
    let testing = Work {
        phase: Phase::Doing(Step::Test),
        step: None,
        ..work
    };
    let commit = until(send(&testing, &Event::Time).work, Step::Commit);
    let mut work = send(&commit, &ends(&commit, StepEnd::Done(Yield::Commit(None)))).work;
    work = until(work, Step::Review);
    work = send(&work, &well(&work)).work;
    assert_eq!(checking(work).reviewed, commit.pushed);
}

#[test]
fn reviews_without_a_word_of_the_user_come_to_an_end() {
    let counts = Counts {
        reviews: REVIEWS,
        ..Counts::default()
    };
    let work = Work {
        reviewed: None,
        counts,
        ..checking(queued())
    };
    let asked = told(&work, facts(&work)).work;
    assert_eq!(need(&asked), &Need::ReviewsUsed);
    let more = wish(&asked, Wish::Go).work;
    assert_eq!(
        (more.phase, more.counts.reviews),
        (Phase::Doing(Step::Review), 0)
    );
    assert_eq!(checking(more).counts.reviews, 1);
}

#[test]
fn a_review_of_another_commit_is_a_question() {
    let work = until(queued(), Step::Review);
    let work = Work {
        pushed: Some(Sha("other".into())),
        ..work
    };
    let work = send(&work, &well(&work)).work;
    assert_eq!(need(&work), &Need::StepUnclear(Step::Review));
}
