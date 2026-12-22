//! One test per flaw and gap, each with one thing wrong.

use super::text_tests::gaps_with_texts;
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::{check, required as named};
use crate::domain::fixtures::at;

/// Everything that a clean pull request needs.
pub fn proven() -> Evidence {
    Evidence {
        head: Sha("a1b2c3".into()),
        checks: vec![required("build", CheckState::Passed)],
        runs: Some(Vec::new()),
        required: vec![named("build")],
        ai_remarks: Vec::new(),
        conflict: Some(false),
        changed_checks: Vec::new(),
        gaps: Vec::new(),
    }
}

fn required(name: &str, state: CheckState) -> Check {
    Check {
        need: Need::Required,
        ..check(name, state)
    }
}

pub fn with_check(check: Check) -> Evidence {
    let checks = [proven().checks, vec![check]].concat();
    Evidence { checks, ..proven() }
}

fn with_gap(gap: Gap) -> Evidence {
    Evidence {
        gaps: vec![gap],
        ..proven()
    }
}

pub fn remark(id: &str, answer: Option<Answered>) -> AiRemark {
    AiRemark {
        id: RemarkId(id.into()),
        kind: RemarkKind::Thread,
        answer,
    }
}

fn fixed(commit: &str, in_branch: Option<bool>) -> Answered {
    Answered::Fixed {
        commit: Sha(commit.into()),
        in_branch,
    }
}

fn with_remarks(ai_remarks: Vec<AiRemark>) -> Evidence {
    Evidence {
        ai_remarks,
        ..proven()
    }
}

pub fn clean() -> Cleanliness {
    Cleanliness::Clean(proven().head)
}

pub fn not_clean(flaw: Flaw) -> Cleanliness {
    Cleanliness::NotClean {
        flaws: vec![flaw],
        gaps: Vec::new(),
    }
}

pub fn unknown(gap: Gap) -> Cleanliness {
    Cleanliness::Unknown(vec![gap])
}

#[test]
fn a_pr_with_every_proof_is_clean() {
    assert_eq!(cleanliness(&proven()), clean());
}

#[test]
fn a_check_that_did_not_pass_is_a_flaw_even_if_it_is_optional() {
    use CheckState::*;
    for state in [Failed, TimedOut, ActionRequired, StartupFailure] {
        let answer = cleanliness(&with_check(check("lint", state)));

        assert_eq!(
            answer,
            not_clean(Flaw::CheckFailed("lint".into())),
            "{state:?}"
        );
    }
}

#[test]
fn a_cancelled_check_is_told_apart_from_a_failed_one() {
    let answer = cleanliness(&with_check(check("lint", CheckState::Cancelled)));

    assert_eq!(answer, not_clean(Flaw::CheckCancelled("lint".into())));
}

#[test]
fn a_conflict_is_a_flaw() {
    let e = Evidence {
        conflict: Some(true),
        ..proven()
    };

    assert_eq!(cleanliness(&e), not_clean(Flaw::Conflict));
}

#[test]
fn an_ai_remark_is_open_until_it_is_fixed_resolved_or_rejected_with_a_reason() {
    let cases = [
        (None, false),
        (Some(Answered::Seen), false),
        (Some(Answered::Rejected(" \u{200b}\n".into())), false),
        (Some(fixed("", Some(true))), false),
        (Some(fixed("", None)), false),
        (Some(fixed("d4e5f6", Some(false))), false),
        (Some(Answered::Rejected("The API needs it.".into())), true),
        (Some(fixed("d4e5f6", Some(true))), true),
        (Some(Answered::Resolved), true),
    ];

    for (answer, is_settled) in cases {
        let e = with_remarks(vec![remark("r1", answer.clone())]);
        let expected = if is_settled {
            clean()
        } else {
            not_clean(Flaw::OpenAiRemark(RemarkId("r1".into())))
        };
        assert_eq!(cleanliness(&e), expected, "{answer:?}");
    }
}

#[test]
fn having_seen_it_settles_only_a_summary() {
    let cases = [
        (RemarkKind::Summary, true),
        (RemarkKind::Thread, false),
        (RemarkKind::ChangesRequested, false),
    ];

    for (kind, is_settled) in cases {
        let of_kind = |answer| AiRemark {
            kind,
            ..remark("r1", answer)
        };
        let seen = cleanliness(&with_remarks(vec![of_kind(Some(Answered::Seen))]));
        assert_eq!(seen == clean(), is_settled, "{kind:?}");
        let unread = cleanliness(&with_remarks(vec![of_kind(None)]));
        let open = Flaw::OpenAiRemark(RemarkId("r1".into()));
        assert_eq!(unread, not_clean(open), "{kind:?}");
    }
}

#[test]
fn a_fix_that_may_not_be_in_the_branch_leaves_a_doubt() {
    let e = with_remarks(vec![remark("r1", Some(fixed("d4e5f6", None)))]);

    let expected = unknown(Gap::FixUnconfirmed(RemarkId("r1".into())));
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn a_pass_does_not_hide_a_failure_of_the_same_name() {
    let passed = proven().checks[0].clone();
    let failed = |app: Option<u64>, job| Check {
        app,
        job: Some(job),
        state: CheckState::Failed,
        at: Some(at(0)),
        ..passed.clone()
    };
    let expected = not_clean(Flaw::CheckFailed("build".into()));

    for check in [failed(Some(1), 2), failed(Some(2), 1), failed(None, 1)] {
        assert_eq!(cleanliness(&with_check(check)), expected);
    }
}

#[test]
fn a_deployment_that_needs_an_approval_is_not_waited_for() {
    let answer = cleanliness(&with_check(check("deploy", CheckState::AwaitingApproval)));

    assert_eq!(answer, unknown(Gap::ApprovalPending("deploy".into())));
}

#[test]
fn a_new_ai_remark_opens_an_answered_thread_again() {
    let e = with_remarks(vec![
        remark("r1", Some(Answered::Resolved)),
        remark("r2", None),
    ]);

    let expected = not_clean(Flaw::OpenAiRemark(RemarkId("r2".into())));
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn unfinished_checks_are_waited_for() {
    use CheckState::*;
    for state in [Waiting, Running] {
        let answer = cleanliness(&with_check(check("lint", state)));

        assert_eq!(answer, unknown(Gap::StillRunning("lint".into())));
    }
}

#[test]
fn a_check_that_github_gave_up_on_has_to_start_again() {
    let answer = cleanliness(&with_check(check("lint", CheckState::Stale)));

    assert_eq!(answer, unknown(Gap::CheckStale("lint".into())));
}

#[test]
fn a_check_state_we_do_not_know_is_never_clean() {
    let answer = cleanliness(&with_check(check("lint", CheckState::Other)));

    assert_eq!(answer, unknown(Gap::CheckUnclear("lint".into())));
}

#[test]
fn only_skipped_checks_prove_nothing() {
    let skipped = vec![
        required("build", CheckState::Skipped),
        check("lint", CheckState::Neutral),
    ];
    for checks in [Vec::new(), skipped] {
        let e = Evidence {
            checks,
            required: Vec::new(),
            ..proven()
        };
        assert_eq!(cleanliness(&e), unknown(Gap::NoCheckRan));
    }
}

#[test]
fn skipped_checks_do_no_harm_beside_a_passed_one() {
    for state in [CheckState::Skipped, CheckState::Neutral] {
        let e = with_check(check("docs", state));
        assert_eq!(cleanliness(&e), clean());
    }
}

#[test]
fn a_required_check_that_never_started_is_missing() {
    let e = Evidence {
        required: vec![named("build"), named("deploy")],
        ..proven()
    };

    let expected = unknown(Gap::RequiredMissing("deploy".into()));
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn a_check_that_may_be_required_leaves_a_doubt() {
    let e = with_check(Check {
        need: Need::Unknown,
        ..check("lint", CheckState::Passed)
    });

    assert_eq!(cleanliness(&e), unknown(Gap::RequiredUnknown));
}

#[test]
fn an_unknown_conflict_is_waited_for() {
    let e = Evidence {
        conflict: None,
        ..proven()
    };

    assert_eq!(cleanliness(&e), unknown(Gap::MergeStatePending));
}

#[test]
fn changed_checks_are_for_the_user_to_judge() {
    // The second one should not be here, but a doubt too many does no harm.
    for file in [".github/workflows/ci.yml", "src/card.rs"] {
        let e = Evidence {
            changed_checks: vec![file.into()],
            ..proven()
        };
        assert_eq!(cleanliness(&e), unknown(Gap::ChecksChanged(file.into())));
    }
}

#[test]
fn without_a_commit_nothing_was_read() {
    let e = Evidence {
        head: Sha(String::new()),
        ..proven()
    };

    assert_eq!(cleanliness(&e), unknown(Gap::NotReadYet));
}

#[test]
fn every_gap_from_reading_prevents_clean() {
    for (gap, ..) in gaps_with_texts() {
        assert_eq!(cleanliness(&with_gap(gap.clone())), unknown(gap));
    }
}

/// What we did not see may still be there, so nothing is called missing.
#[test]
fn unreadable_checks_are_never_clean() {
    let causes = [
        Gap::NotReadYet,
        Gap::ChecksNotReadable,
        Gap::SourceFailed("checks".into()),
        Gap::MoreThanWeRead("checks".into()),
    ];
    for gap in causes {
        let e = Evidence {
            checks: Vec::new(),
            ..with_gap(gap.clone())
        };
        assert_eq!(cleanliness(&e), unknown(gap));
    }
}

#[test]
fn one_flaw_beats_all_gaps() {
    let gaps: Vec<Gap> = gaps_with_texts().into_iter().map(|(gap, ..)| gap).collect();
    let e = Evidence {
        gaps: gaps.clone(),
        ..with_check(check("lint", CheckState::Failed))
    };

    let expected = Cleanliness::NotClean {
        flaws: vec![Flaw::CheckFailed("lint".into())],
        gaps,
    };
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn an_old_pass_does_not_hide_a_new_attempt() {
    let rerun = Check {
        attempt: Some(2),
        ..required("build", CheckState::Waiting)
    };

    let expected = unknown(Gap::StillRunning("build".into()));
    assert_eq!(cleanliness(&with_check(rerun)), expected);
}

#[test]
fn reasons_are_sorted_by_importance_and_named_once() {
    let running = Gap::StillRunning("e2e".into());
    let e = Evidence {
        conflict: Some(true),
        checks: vec![
            check("e2e", CheckState::Running),
            check("lint", CheckState::Failed),
            Check {
                workflow: None,
                ..check("lint", CheckState::Failed)
            },
        ],
        gaps: vec![Gap::MergeStatePending, running.clone(), Gap::NotReadYet],
        ..with_remarks(vec![remark("r2", None), remark("r1", None)])
    };

    let expected = Cleanliness::NotClean {
        flaws: vec![
            Flaw::Conflict,
            Flaw::CheckFailed("lint".into()),
            Flaw::OpenAiRemark(RemarkId("r1".into())),
            Flaw::OpenAiRemark(RemarkId("r2".into())),
        ],
        gaps: vec![Gap::NotReadYet, running, Gap::MergeStatePending],
    };
    assert_eq!(cleanliness(&e), expected);
}
