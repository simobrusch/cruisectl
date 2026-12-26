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
        not_told: Vec::new(),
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
        not_told: Vec::new(),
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

/// The fix leaves these files. It has told the agent all but these points.
fn left_out(work: &Work, tree: Tree, points: &[Open]) -> Work {
    let files = Yield::Files {
        tree,
        answers: Vec::new(),
        not_told: points.to_vec(),
    };
    send(work, &ends(work, StepEnd::Done(files))).work
}

/// The check has passed meanwhile, for example.
#[test]
fn an_agent_that_was_told_nothing_did_not_stand_still() {
    let work = commented();
    let work = left_out(&work, last_files(&work), &points());
    assert_eq!((work.phase, &work.hold), (Phase::Doing(Step::Test), &None));
    assert_eq!(work.open, points());

    // GitHub knows how it stands now.
    let work = commits_nothing(work);
    assert_eq!((work.phase, &work.hold), (Phase::Checking, &None));
    let clean = told(&work, facts(&work)).work;
    assert_eq!(clean.phase, Phase::Doing(Step::Describe));
}

/// Nothing in the folder can settle such a point.
#[test]
fn a_question_about_the_description_keeps_the_orders() {
    let work = commented();
    let wished = order(1, "Use the old form");
    let words = points()[1].clone();
    let work = Work {
        open: vec![points()[0].clone(), wished.clone()],
        ..work
    };
    let result = Yield::OnlyWords {
        tree: last_files(&work),
        points: vec![words.clone()],
    };
    let asked = send(&work, &ends(&work, StepEnd::Done(result))).work;
    assert_eq!(asked.phase, Phase::Checking);
    assert_eq!(asked.open, [wished, words]);
}

/// Whoever answers has read it, so what comes up next gets all rounds again.
#[test]
fn an_answer_about_the_description_begins_new_rounds() {
    let work = Work {
        round: ROUNDS,
        ..commented()
    };
    let words = points()[1].clone();
    let result = Yield::OnlyWords {
        tree: last_files(&work),
        points: vec![words.clone()],
    };
    let asked = send(&work, &ends(&work, StepEnd::Done(result))).work;
    let decided = |is_wanted| {
        let point = words.clone();
        wish(&asked, Wish::Decide { point, is_wanted }).work
    };

    let corrected = wish(&asked, Wish::Go).work;
    assert_eq!((corrected.round, corrected.reviewed), (0, None));
    let left = decided(false);
    assert_eq!((left.round, &left.hold), (0, &None));
    assert_eq!(left.reviewed, asked.reviewed);
    // No agent can do that, so it is still a question.
    assert_eq!(decided(true), asked);
}

/// A new review of the same commit would find the same.
#[test]
fn after_another_question_about_a_fix_the_fix_goes_on() {
    let work = commented();
    let failed = StepEnd::Failed {
        why: "The program is missing".into(),
        again: false,
    };
    let asked = send(&work, &ends(&work, failed)).work;
    let work = until(wish(&asked, Wish::Go).work, Step::Fix);
    assert_eq!(work.reviewed, asked.reviewed);
    assert_eq!(work.counts.reviews, 0);
}

/// The agent may have thrown away what came after them.
#[test]
fn older_files_are_a_question_also_if_the_agent_was_told_nothing() {
    let work = commented();
    let (now, older) = (last_files(&work), Tree("older".into()));
    let trees = vec![now.clone(), older.clone(), Tree("newer".into())];
    let files = Files {
        trees,
        ..work.files.clone()
    };
    let work = Work { files, ..work };
    let asked = left_out(&work, older, &points());
    let (sign, open) = (Standstill::OldTree, Vec::new());
    assert_eq!(need(&asked), &Need::NoProgress { sign, open });

    // Nobody remembers all files that were there.
    let files = Files {
        has_gap: true,
        ..work.files.clone()
    };
    let forgotten = Work {
        files,
        ..work.clone()
    };
    let asked = left_out(&forgotten, Tree("other".into()), &points());
    let (sign, open) = (Standstill::MaybeOldTree, Vec::new());
    assert_eq!(need(&asked), &Need::NoProgress { sign, open });

    // Those of the newest commit are the ones that GitHub has.
    let back = left_out(&work, now, &points());
    assert_eq!((back.phase, back.hold), (Phase::Doing(Step::Test), None));
}

#[test]
fn points_that_an_agent_was_never_told_about_do_not_end_forever() {
    let mut work = checking(queued());
    for _ in 0..10 {
        work = told(&work, comments(&work)).work;
        if work.hold.is_some() {
            break;
        }
        let fix = until(work, Step::Fix);
        work = commits_nothing(left_out(&fix, last_files(&fix), &points()));
    }
    assert_eq!(need(&work), &Need::RoundsUsed(points().to_vec()));
}

#[test]
fn what_an_agent_was_not_told_stays_open_beside_a_fix() {
    let [told, other] = points();
    let work = left_out(
        &commented(),
        Tree("fixed".into()),
        std::slice::from_ref(&other),
    );
    assert_eq!((work.hold, work.open), (None, vec![other]));

    let work = commented();
    let still = left_out(&work, last_files(&work), &points()[1..]);
    let sign = Standstill::NothingChanged;
    let open = vec![told];
    assert_eq!(need(&still), &Need::NoProgress { sign, open });
}

/// Otherwise its old reason would be shown and judged although nobody says it any more.
#[test]
fn a_comment_that_is_fixed_after_all_is_not_rejected_any_more() {
    let [comment, finding] = points();
    let work = commented();
    let old = |point: &Open| Rejection {
        point: point.clone(),
        reason: REASON.into(),
    };
    let other = Open::Remark(remark("other").id);
    let rejected = vec![old(&comment), old(&finding), old(&other)];
    let work = Work { rejected, ..work };
    let fixed = |point: Open| Answer {
        point,
        how: Settled::Fixed,
    };
    let files = Yield::Files {
        tree: Tree("fixed".into()),
        answers: vec![fixed(comment), fixed(other.clone())],
        not_told: Vec::new(),
    };

    let work = send(&work, &ends(&work, StepEnd::Done(files))).work;

    let left: Vec<Open> = work.rejected.into_iter().map(|old| old.point).collect();
    assert_eq!(left, [finding, other], "it wasn't told about the last one");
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
