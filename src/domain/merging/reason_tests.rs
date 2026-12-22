//! Why GitHub blocks a merge.

use super::tests::{blocked, blocked_by};
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::check;

fn with_build(state: CheckState) -> MergeFacts {
    MergeFacts {
        checks: vec![check("build", state)],
        ..blocked()
    }
}

#[test]
fn the_decision_of_the_reviewers_explains_a_block() {
    let cases = [
        (ReviewDecision::Missing, MergeBlock::ReviewMissing),
        (
            ReviewDecision::ChangesRequested,
            MergeBlock::ChangesRequested,
        ),
        (ReviewDecision::NotNeeded, MergeBlock::UnknownReason),
    ];

    for (review, block) in cases {
        let f = MergeFacts {
            review,
            ..blocked()
        };
        assert_eq!(merge_state(&f), blocked_by(vec![block]));
    }
}

#[test]
fn a_broken_rule_explains_a_block_and_without_the_rule_it_does_not() {
    let cases = [
        (
            MergeFacts {
                code_owner_missing: true,
                ..blocked()
            },
            MergeBlock::CodeOwnerMissing,
        ),
        (
            MergeFacts {
                last_push_unapproved: true,
                ..blocked()
            },
            MergeBlock::LastPushNotApproved,
        ),
        (
            MergeFacts {
                open_threads: 2,
                ..blocked()
            },
            MergeBlock::OpenThreads(2),
        ),
        (
            MergeFacts {
                unsigned_commits: true,
                ..blocked()
            },
            MergeBlock::NotSigned,
        ),
    ];

    for (f, block) in cases {
        assert_eq!(merge_state(&f), blocked_by(vec![block]));
        let without_rule = MergeFacts {
            rules: Vec::new(),
            ..f
        };
        let unexplained = blocked_by(vec![MergeBlock::UnknownReason]);
        assert_eq!(merge_state(&without_rule), unexplained);
    }
}

#[test]
fn a_required_check_explains_a_block() {
    let build = || String::from("build");
    let cases = [
        (CheckState::Failed, MergeBlock::CheckFailed(build())),
        (CheckState::Running, MergeBlock::CheckRunning(build())),
        (CheckState::Stale, MergeBlock::CheckStale(build())),
        (
            CheckState::AwaitingApproval,
            MergeBlock::CheckNeedsApproval(build()),
        ),
        (CheckState::Skipped, MergeBlock::UnknownReason),
    ];

    for (state, block) in cases {
        assert_eq!(merge_state(&with_build(state)), blocked_by(vec![block]));
    }
}

#[test]
fn a_required_check_that_never_started_explains_a_block() {
    let f = MergeFacts {
        checks: Vec::new(),
        ..blocked()
    };

    let missing = MergeBlock::CheckMissing("build".into());
    assert_eq!(merge_state(&f), blocked_by(vec![missing]));
}

#[test]
fn a_check_of_another_app_does_not_count_as_the_required_one() {
    let with_app = |app, state| MergeFacts {
        checks: vec![Check {
            app,
            ..check("build", state)
        }],
        required: vec![Required {
            name: "build".into(),
            app: Some(1),
        }],
        ..blocked()
    };
    let missing = blocked_by(vec![MergeBlock::CheckMissing("build".into())]);
    for state in [CheckState::Passed, CheckState::Failed] {
        assert_eq!(merge_state(&with_app(Some(2), state)), missing);
    }

    let doubtful = |gaps| MergeState::Blocked {
        by: vec![MergeBlock::UnknownReason],
        gaps,
    };
    let app_unknown = Gap::RequiredAppUnknown("build".into());
    let passed = with_app(None, CheckState::Passed);
    assert_eq!(merge_state(&passed), doubtful(vec![app_unknown.clone()]));
    let failed = with_app(None, CheckState::Failed);
    let expected = doubtful(vec![Gap::RequiredUnknown, app_unknown]);
    assert_eq!(merge_state(&failed), expected);
}

#[test]
fn a_required_check_that_failed_and_was_skipped_later_leaves_a_doubt() {
    let skipped = Check {
        attempt: Some(2),
        ..check("build", CheckState::Skipped)
    };
    let f = MergeFacts {
        checks: vec![check("build", CheckState::Failed), skipped],
        ..blocked()
    };

    let expected = MergeState::Blocked {
        by: vec![MergeBlock::UnknownReason],
        gaps: vec![Gap::MaybeReplaced("build".into())],
    };
    assert_eq!(merge_state(&f), expected);
}

#[test]
fn a_required_check_that_was_cancelled_and_skipped_later_has_to_start_again() {
    let skipped = Check {
        run: Some(2),
        ..check("build", CheckState::Skipped)
    };
    let f = MergeFacts {
        checks: vec![check("build", CheckState::Cancelled), skipped],
        ..blocked()
    };

    let check = "build".into();
    let expected = MergeState::Blocked {
        by: vec![MergeBlock::UnknownReason],
        gaps: vec![Gap::CancelledThenSkipped { check, run: 1 }],
    };
    assert_eq!(merge_state(&f), expected);
}

#[test]
fn a_required_check_that_failed_in_an_older_push_explains_a_block() {
    let after_push = |run, state| Check {
        run: Some(run),
        event: Some("push".into()),
        pr: None,
        ..check("build", state)
    };
    let f = MergeFacts {
        checks: vec![
            after_push(1, CheckState::Failed),
            after_push(2, CheckState::Passed),
        ],
        ..blocked()
    };

    let failed = MergeBlock::CheckFailed("build".into());
    assert_eq!(merge_state(&f), blocked_by(vec![failed]));
}

#[test]
fn an_optional_check_does_not_explain_a_block() {
    let f = MergeFacts {
        required: Vec::new(),
        ..with_build(CheckState::Failed)
    };

    assert_eq!(merge_state(&f), blocked_by(vec![MergeBlock::UnknownReason]));
}

#[test]
fn only_the_newest_attempt_explains_a_block() {
    let rerun = Check {
        attempt: Some(2),
        ..check("build", CheckState::Waiting)
    };
    let f = MergeFacts {
        checks: vec![rerun, check("build", CheckState::Failed)],
        ..blocked()
    };

    let running = MergeBlock::CheckRunning("build".into());
    assert_eq!(merge_state(&f), blocked_by(vec![running]));
}

#[test]
fn an_unexplained_block_says_so() {
    assert_eq!(
        merge_state(&blocked()),
        blocked_by(vec![MergeBlock::UnknownReason])
    );
    // GitHub would also say this to somebody who may merge.
    let read_only = MergeFacts {
        may_merge: Some(false),
        ..blocked()
    };
    assert_eq!(
        merge_state(&read_only),
        blocked_by(vec![MergeBlock::NoRight, MergeBlock::UnknownReason])
    );
}

#[test]
fn a_block_names_what_may_be_missing_in_its_reasons() {
    let maybe_required = Check {
        need: Need::Unknown,
        ..check("lint", CheckState::Failed)
    };
    let cases = [
        (
            with_build(CheckState::Other),
            Gap::CheckUnclear("build".into()),
        ),
        (
            MergeFacts {
                checks: vec![check("build", CheckState::Passed), maybe_required],
                ..blocked()
            },
            Gap::RequiredUnknown,
        ),
        (
            MergeFacts {
                review: ReviewDecision::Other,
                ..blocked()
            },
            Gap::MergeStateUnclear,
        ),
        (
            MergeFacts {
                checks: Vec::new(),
                gaps: vec![Gap::ChecksNotReadable],
                ..blocked()
            },
            Gap::ChecksNotReadable,
        ),
    ];

    for (f, gap) in cases {
        let expected = MergeState::Blocked {
            by: vec![MergeBlock::UnknownReason],
            gaps: vec![gap],
        };
        assert_eq!(merge_state(&f), expected);
    }
}

#[test]
fn an_optional_check_that_was_skipped_later_explains_nothing() {
    let skipped = Check {
        run: Some(2),
        ..check("docs", CheckState::Skipped)
    };
    for old in [CheckState::Failed, CheckState::Cancelled] {
        let f = MergeFacts {
            checks: vec![check("docs", old), skipped.clone()],
            required: Vec::new(),
            ..blocked()
        };
        let expected = blocked_by(vec![MergeBlock::UnknownReason]);
        assert_eq!(merge_state(&f), expected, "{old:?}");
    }
}
