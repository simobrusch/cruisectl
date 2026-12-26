//! What becomes of a finding after the writer has answered.

use super::*;
use crate::domain::work::{Answer, Rejection, Settled};

fn says(id: &str, how: Settled) -> FixAnswers {
    let point = finding_point(id);
    FixAnswers {
        answers: vec![Answer { point, how }],
        against_user: Vec::new(),
    }
}

fn no(reason: &str) -> Settled {
    Settled::Rejected(reason.into())
}

/// The state of one finding after this answer to it.
fn after(finding: &AiFinding, answers: &FixAnswers, fix: Option<&Sha>) -> AiFinding {
    let mut all = settle_findings(std::slice::from_ref(finding), answers, fix);
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn rejected(reply: Reply) -> FindingState {
    FindingState::Rejected {
        reason: said("Wrong."),
        reply,
    }
}

#[test]
fn a_fix_is_a_claim_about_its_commit() {
    let before = finding("f", "Leaks.");
    let answers = says("f", Settled::Fixed);
    let after = after(&before, &answers, Some(&next_commit()));

    let state = FindingState::Fixed(next_commit());
    assert_eq!(after, AiFinding { state, ..before });
    // Only a review can say that it is gone.
    assert!(after.starts_round());
}

#[test]
fn fixed_without_a_change_is_not_fixed() {
    let before = finding("f", "Leaks.");
    let answers = says("f", Settled::Fixed);

    assert_eq!(after(&before, &answers, None), before);
    // The reviewer has seen it in this very commit.
    assert_eq!(after(&before, &answers, Some(&head())), before);
}

#[test]
fn a_rejection_waits_for_the_next_review() {
    let before = finding("f", "Leaks.");
    // It needs no commit.
    let after = after(&before, &says("f", no("Wrong.")), None);

    let state = rejected(Reply::NotYet);
    assert_eq!(after, AiFinding { state, ..before });
    let review = review(vec![after]);
    assert_eq!(review.open_for(&head()), Some(Vec::new()));
    assert!(!review.is_settled(&head()));
}

#[test]
fn a_rejection_without_words_changes_nothing() {
    let before = finding("f", "Leaks.");
    assert_eq!(after(&before, &says("f", no(" ")), None), before);
}

#[test]
fn an_answer_never_changes_what_the_user_decided() {
    let decisions = [Decision::Wants, Decision::Rejects(said("Not now"))];
    for decision in decisions {
        let before = AiFinding {
            decision: Some(decision.clone()),
            ..finding("f", "Leaks.")
        };
        for how in [Settled::Fixed, no("Wrong.")] {
            let after = after(&before, &says("f", how), Some(&next_commit()));
            assert_eq!(after.decision, Some(decision.clone()));
            assert_eq!(after.starts_round(), decision == Decision::Wants);
        }
    }
}

#[test]
fn the_user_can_read_why_the_agent_was_against_it() {
    let before = AiFinding {
        decision: Some(Decision::Wants),
        ..finding("f", "Leaks.")
    };
    let answers = FixAnswers {
        answers: Vec::new(),
        against_user: vec![Rejection {
            point: finding_point("f"),
            reason: "Wrong.".into(),
        }],
    };
    let after = after(&before, &answers, None);
    assert_eq!(after.state, rejected(Reply::NotYet));
    assert!(after.starts_round());
}

/// The same answer can come twice: when the fix ends, and with its commit.
#[test]
fn an_old_answer_changes_nothing_that_is_settled() {
    let states = [
        rejected(Reply::No),
        rejected(Reply::Agrees),
        FindingState::Gone { fixed: None },
    ];
    for state in states {
        let before = AiFinding {
            state,
            ..finding("f", "Leaks.")
        };
        for how in [Settled::Fixed, no("Something else.")] {
            assert_eq!(
                after(&before, &says("f", how), Some(&next_commit())),
                before
            );
        }
    }
}

#[test]
fn other_findings_stay_as_they_were() {
    let findings = [
        finding("a", "Leaks."),
        finding("f", "Slow."),
        finding("b", "Old."),
    ];
    let after = settle_findings(&findings, &says("f", no("Wrong.")), None);
    assert_eq!((&after[0], &after[2]), (&findings[0], &findings[2]));
    assert_eq!(after[1].state, rejected(Reply::NotYet));

    // A comment on GitHub with the same ID is something else.
    let answer = Answer {
        point: remark_point("f"),
        how: no("Wrong."),
    };
    let answers = FixAnswers {
        answers: vec![answer],
        against_user: Vec::new(),
    };
    assert_eq!(settle_findings(&findings, &answers, None), findings);
}
