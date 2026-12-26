//! What the agent rejects and the reviewer holds up. Only the user can settle that.

use jiff::{SignedDuration, Timestamp};

use super::support::*;
use crate::domain::work::*;
use crate::domain::{AiRemark, Answered};

fn finding(id: &str) -> Open {
    Open::Finding(FindingId(id.into()))
}

fn comment(id: &str) -> Open {
    Open::Remark(remark(id).id)
}

/// The agent has rejected these, and nothing else is left to do.
fn rejecting(points: &[Open]) -> Work {
    let reject = |point: &Open| Rejection {
        point: point.clone(),
        reason: "It is meant so".into(),
    };
    Work {
        rejected: points.iter().map(reject).collect(),
        ..checking(queued())
    }
}

fn disputing(work: &Work, points: &[Open]) -> Facts {
    Facts {
        disputes: points.to_vec(),
        ..facts(work)
    }
}

fn decide(work: &Work, point: Open, is_wanted: bool) -> Work {
    wish(work, Wish::Decide { point, is_wanted }).work
}

fn asked(points: &[Open]) -> Work {
    let work = rejecting(points);
    told(&work, disputing(&work, points)).work
}

#[test]
fn a_dispute_is_a_question() {
    let points = [finding("f"), comment("r")];
    let work = asked(&points);
    assert_eq!(need(&work), &Need::Disputed(points.to_vec()));
    assert_eq!(work.phase, Phase::Checking);
}

/// Otherwise the agent could approve its own work.
#[test]
fn a_rejection_that_no_reviewer_has_seen_is_reviewed() {
    let work = rejecting(&[finding("f")]);
    let facts = Facts {
        wants_review: true,
        ..disputing(&work, &[finding("old")])
    };
    let next = told(&work, facts).work;
    assert_eq!(
        (next.phase, &next.hold),
        (Phase::Doing(Step::Review), &None)
    );

    let next = until(next, Step::Review);
    let record = next.step.as_ref().expect("a review");
    assert_eq!(record.before.head, work.pushed, "the same commit once more");
    let again = send(&next, &well(&next)).work;
    assert_eq!(again.counts.reviews, work.counts.reviews + 1);
}

#[test]
fn reviews_of_the_same_commit_come_to_an_end() {
    let work = rejecting(&[finding("f")]);
    let counts = Counts {
        reviews: REVIEWS,
        ..work.counts
    };
    let work = Work { counts, ..work };
    let facts = Facts {
        wants_review: true,
        ..facts(&work)
    };
    assert_eq!(need(&told(&work, facts).work), &Need::ReviewsUsed);
}

#[test]
fn what_is_open_is_fixed_before_anybody_is_asked() {
    let work = rejecting(&[finding("f")]);
    let facts = Facts {
        findings: Some(vec![FindingId("new".into())]),
        wants_review: true,
        ..disputing(&work, &[finding("f")])
    };
    let next = told(&work, facts).work;
    assert_eq!(next.phase, Phase::Doing(Step::Fix));
    assert_eq!(next.open, [finding("new")]);
}

/// The reasons on GitHub can only come once it is known what counts.
#[test]
fn a_dispute_is_asked_before_the_reasons_are_waited_for() {
    let work = rejecting(&[comment("r")]);
    let mut facts = disputing(&work, &[comment("r")]);
    facts.evidence.ai_remarks = vec![remark("r")];
    let next = told(&work, facts).work;
    assert_eq!(need(&next), &Need::Disputed(vec![comment("r")]));
}

/// The user wants it fixed, and the agent has rejected it once more.
#[test]
fn a_finding_that_counts_is_never_settled_by_the_agent() {
    let work = rejecting(&[finding("f")]);
    let facts = Facts {
        findings: Some(vec![FindingId("f".into())]),
        ..facts(&work)
    };
    let next = told(&work, facts).work;
    assert_eq!(need(&next), &Need::Disputed(vec![finding("f")]));
}

#[test]
fn what_the_user_wants_fixed_reaches_the_agent() {
    let work = Work {
        round: ROUNDS,
        ..asked(&[finding("f"), comment("r")])
    };
    let half = decide(&work, finding("f"), true);
    assert_eq!(need(&half), &Need::Disputed(vec![comment("r")]));

    let done = decide(&half, comment("r"), true);
    assert_eq!((&done.hold, done.phase), (&None, Phase::Checking));
    assert_eq!(done.rejected, []);
    let mut facts = facts(&done);
    facts.findings = Some(vec![FindingId("f".into())]);
    facts.evidence.ai_remarks = vec![remark("r")];
    let fix = told(&done, facts).work;
    assert_eq!((fix.phase, fix.round), (Phase::Doing(Step::Fix), 1));
    assert_eq!(fix.open, [comment("r"), finding("f")]);
}

/// The reason of the agent still belongs to its comment on GitHub.
#[test]
fn what_the_user_leaves_is_settled() {
    let points = [finding("f"), comment("r")];
    let work = asked(&points);
    let work = decide(&decide(&work, finding("f"), false), comment("r"), false);
    assert_eq!((&work.hold, work.phase), (&None, Phase::Checking));
    let visible: Vec<Open> = work.rejected.iter().map(|old| old.point.clone()).collect();
    assert_eq!(visible, points);

    let mut facts = facts(&work);
    facts.evidence.ai_remarks = vec![AiRemark {
        answer: Some(Answered::Rejected("It is meant so".into())),
        ..remark("r")
    }];
    assert_eq!(told(&work, facts).work.phase, Phase::Doing(Step::Describe));
}

/// To go on without a word about it would settle it one way or the other.
#[test]
fn going_on_decides_nothing() {
    let work = asked(&[finding("f")]);
    assert_eq!(wish(&work, Wish::Go).work, work);
    let other = decide(&work, finding("another"), true);
    assert_eq!(need(&other), &Need::Disputed(vec![finding("f")]));
}

/// The user can also decide without a question, for example about a small finding.
#[test]
fn a_decision_about_a_clean_work_looks_again() {
    let clean = Work {
        phase: Phase::Clean,
        described: rejecting(&[]).pushed,
        ..rejecting(&[finding("f")])
    };
    let next = decide(&clean, finding("f"), true);
    assert_eq!((next.phase, next.hold), (Phase::Checking, None));
    assert_eq!(next.rejected, []);
    assert_eq!(next.described, None);
}

#[test]
fn a_decision_never_gets_in_the_way() {
    let work = rejecting(&[finding("f")]);
    let fixing = until(told(&work, failing(&work, "lint", "bad")).work, Step::Fix);
    let next = wish(
        &fixing,
        Wish::Decide {
            point: finding("f"),
            is_wanted: true,
        },
    );
    assert_eq!(next.order, None);
    assert_eq!(next.work.step, fixing.step);
    assert_eq!(next.work.rejected, []);

    let taken = wish(&work, Wish::TakeOver).work;
    let next = decide(&taken, finding("f"), true);
    assert_eq!((next.hold, next.rejected), (taken.hold, vec![]));
}

/// Nobody reviews it any more, so the agent would settle it alone.
#[test]
fn the_team_never_gets_a_dispute_in_silence() {
    let points = [finding("f"), comment("r")];
    let work = rejecting(&points);
    let is_ready = |disputes: &[Open], unjudged: &[Open]| Facts {
        pr: PrState::Ready,
        disputes: disputes.to_vec(),
        unjudged: unjudged.to_vec(),
        wants_review: !unjudged.is_empty(),
        ..facts(&work)
    };
    for facts in [
        is_ready(&points, &[]),
        is_ready(&[], &points),
        is_ready(&points[..1], &points[1..]),
        is_ready(&points, &points),
        // The newest commit has no review yet.
        Facts {
            findings: None,
            ..is_ready(&points, &[])
        },
    ] {
        let next = told(&work, facts.clone());
        assert_eq!((next.work.phase, &next.order), (Phase::WithTeam, &None));
        let open = Need::NotCleanWithTeam(points.to_vec());
        assert_eq!(need(&next.work), &open);
        let left = wish(&next.work, Wish::Go).work;
        assert_eq!(told(&left, facts).work.hold, None, "it asks only once");
    }
    // What is settled is no news.
    assert_eq!(told(&work, is_ready(&[], &[])).work.hold, None);
}

/// The user has seen the question and sent the work all the same.
#[test]
fn a_dispute_that_the_user_knows_is_no_news() {
    let points = [finding("f")];
    let sent = wish(&asked(&points), Wish::Sent).work;
    assert_eq!((sent.phase, &sent.hold), (Phase::WithTeam, &None));
    assert_eq!(told(&sent, disputing(&sent, &points)).work.hold, None);
}

/// The user reads all points at once, so the second answer names the same time.
#[test]
fn a_dispute_stays_the_same_question_until_its_last_point_is_answered() {
    let work = Work {
        since: Timestamp::UNIX_EPOCH,
        ..asked(&[finding("f"), finding("g")])
    };
    let next = decide(&work, finding("f"), false);
    assert_eq!(need(&next), &Need::Disputed(vec![finding("g")]));
    assert_eq!(next.since, work.since);
    let next = decide(&next, finding("g"), false);
    assert_eq!(next.hold, None);
    assert!(next.since > work.since);
}

/// Two windows can show the same question, and the clock can go back between two answers.
#[test]
fn an_answered_question_is_over_by_the_clock_too() {
    let work = Work {
        since: Timestamp::MAX - SignedDuration::from_hours(1),
        ..asked(&[finding("f")])
    };
    let next = decide(&work, finding("f"), false);
    assert_eq!(next.hold, None);
    assert!(next.since > work.since);
    let again = decide(&next, finding("f"), true);
    assert!(again.since > next.since);
}
