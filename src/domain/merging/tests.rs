//! When a merge is possible, and what a gap means for it.

use super::*;
use crate::domain::checks::tests::{check, required};
use crate::domain::{CheckState, Cleanliness, Evidence, Flaw, Sha, cleanliness};

/// A pull request that nothing stops.
pub fn ready() -> MergeFacts {
    MergeFacts {
        status: MergeStatus::Clean,
        may_merge: Some(true),
        draft: false,
        conflict: Some(false),
        review: ReviewDecision::Approved,
        rules: vec![
            Rule::CodeOwnerReview,
            Rule::LastPushApproval,
            Rule::ResolvedThreads,
            Rule::SignedCommits,
        ],
        code_owner_missing: false,
        last_push_unapproved: false,
        unsigned_commits: false,
        open_threads: 0,
        checks: vec![check("build", CheckState::Passed)],
        required: vec![required("build")],
        queue: Some(MergeQueue::Absent),
        gaps: Vec::new(),
    }
}

/// GitHub says no, and does not say why.
pub fn blocked() -> MergeFacts {
    MergeFacts {
        status: MergeStatus::Blocked,
        ..ready()
    }
}

pub fn blocked_by(by: Vec<MergeBlock>) -> MergeState {
    MergeState::Blocked {
        by,
        gaps: Vec::new(),
    }
}

fn unknown(gap: Gap) -> MergeState {
    MergeState::Unknown(vec![gap])
}

#[test]
fn a_pr_that_github_would_merge_is_ready() {
    use MergeStatus::*;
    for status in [Clean, HasHooks] {
        let f = MergeFacts { status, ..ready() };
        assert_eq!(merge_state(&f), MergeState::Ready, "{status:?}");
    }
}

#[test]
fn an_unstable_pr_without_an_open_check_is_doubtful() {
    let with = |checks| MergeFacts {
        status: MergeStatus::Unstable,
        checks,
        ..ready()
    };
    let passed = check("build", CheckState::Passed);

    let state = merge_state(&with(vec![passed.clone()]));
    assert_eq!(state, unknown(Gap::MergeStateUnclear));

    let running = check("lint", CheckState::Running);
    let state = merge_state(&with(vec![passed, running]));
    assert_eq!(state, MergeState::Ready, "it says why");
}

#[test]
fn an_unstable_pr_is_mergeable_but_not_clean() {
    let checks = vec![
        check("build", CheckState::Passed),
        check("lint", CheckState::Failed),
    ];
    let f = MergeFacts {
        status: MergeStatus::Unstable,
        checks: checks.clone(),
        ..ready()
    };
    let e = Evidence {
        head: Sha("a1b2c3".into()),
        checks,
        runs: Some(Vec::new()),
        required: f.required.clone(),
        ai_remarks: Vec::new(),
        conflict: f.conflict,
        changed_checks: Vec::new(),
        gaps: Vec::new(),
    };

    assert_eq!(merge_state(&f), MergeState::Ready);
    let expected = Cleanliness::NotClean {
        flaws: vec![Flaw::CheckFailed("lint".into())],
        gaps: Vec::new(),
    };
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn some_things_stop_a_merge_although_github_says_yes() {
    let cases = [
        (
            MergeFacts {
                may_merge: Some(false),
                ..ready()
            },
            MergeBlock::NoRight,
        ),
        (
            MergeFacts {
                queue: Some(MergeQueue::In),
                ..ready()
            },
            MergeBlock::InQueue,
        ),
        (
            MergeFacts {
                draft: true,
                ..ready()
            },
            MergeBlock::Draft,
        ),
        (
            MergeFacts {
                conflict: Some(true),
                ..ready()
            },
            MergeBlock::Conflict,
        ),
    ];

    for (f, block) in cases {
        assert_eq!(merge_state(&f), blocked_by(vec![block]));
    }
}

#[test]
fn with_a_merge_queue_ready_means_that_it_can_be_queued() {
    let f = MergeFacts {
        queue: Some(MergeQueue::NotIn),
        ..ready()
    };

    assert_eq!(merge_state(&f), MergeState::Ready);
}

#[test]
fn a_status_of_github_can_be_the_reason_itself() {
    let cases = [
        (MergeStatus::Draft, MergeBlock::Draft),
        (MergeStatus::Behind, MergeBlock::Behind),
        (MergeStatus::Dirty, MergeBlock::Conflict),
    ];

    for (status, block) in cases {
        let f = MergeFacts { status, ..ready() };
        assert_eq!(merge_state(&f), blocked_by(vec![block]));
    }
}

#[test]
fn a_conflict_that_github_found_is_not_waited_for() {
    let f = MergeFacts {
        status: MergeStatus::Dirty,
        conflict: None,
        ..ready()
    };

    assert_eq!(merge_state(&f), blocked_by(vec![MergeBlock::Conflict]));
}

#[test]
fn what_github_does_not_know_or_we_do_not_understand_is_unknown() {
    let cases = [
        (
            MergeFacts {
                status: MergeStatus::Calculating,
                ..ready()
            },
            Gap::MergeStatePending,
        ),
        (
            MergeFacts {
                conflict: None,
                ..ready()
            },
            Gap::MergeStatePending,
        ),
        (
            MergeFacts {
                status: MergeStatus::Other,
                ..ready()
            },
            Gap::MergeStateUnclear,
        ),
        (
            MergeFacts {
                may_merge: None,
                ..ready()
            },
            Gap::RightUnknown,
        ),
        (
            MergeFacts {
                queue: None,
                ..ready()
            },
            Gap::QueueUnknown,
        ),
    ];

    for (f, gap) in cases {
        assert_eq!(merge_state(&f), unknown(gap));
    }
}

#[test]
fn a_known_block_beats_an_open_question() {
    let f = MergeFacts {
        status: MergeStatus::Calculating,
        draft: true,
        ..ready()
    };

    let expected = MergeState::Blocked {
        by: vec![MergeBlock::Draft],
        gaps: vec![Gap::MergeStatePending],
    };
    assert_eq!(merge_state(&f), expected);
}

#[test]
fn only_gaps_about_the_merge_cast_doubt_on_githubs_yes() {
    let with_gap = |gap| MergeFacts {
        gaps: vec![gap],
        ..ready()
    };
    for gap in [Gap::NotReadYet, Gap::SourceFailed("shop/pay".into())] {
        assert_eq!(merge_state(&with_gap(gap.clone())), unknown(gap));
    }
    for gap in [
        Gap::ChecksNotReadable,
        Gap::ChecksChanged("ci.yml".into()),
        Gap::NoCheckRan,
    ] {
        assert_eq!(merge_state(&with_gap(gap)), MergeState::Ready);
    }
}

#[test]
fn blocks_are_sorted_by_importance_whatever_the_order_of_the_facts() {
    let f = MergeFacts {
        may_merge: Some(false),
        draft: true,
        conflict: Some(true),
        review: ReviewDecision::ChangesRequested,
        code_owner_missing: true,
        last_push_unapproved: true,
        unsigned_commits: true,
        open_threads: 2,
        checks: vec![
            check("e2e", CheckState::Running),
            check("build", CheckState::Failed),
        ],
        required: ["deploy", "e2e", "build"].map(required).to_vec(),
        status: MergeStatus::Behind,
        ..ready()
    };
    let expected = vec![
        MergeBlock::NoRight,
        MergeBlock::Draft,
        MergeBlock::Conflict,
        MergeBlock::Behind,
        MergeBlock::ChangesRequested,
        MergeBlock::CheckFailed("build".into()),
        MergeBlock::CheckMissing("deploy".into()),
        MergeBlock::NotSigned,
        MergeBlock::OpenThreads(2),
        MergeBlock::CodeOwnerMissing,
        MergeBlock::LastPushNotApproved,
        MergeBlock::CheckRunning("e2e".into()),
    ];

    let mut mixed = f.clone();
    mixed.checks.reverse();
    mixed.required.reverse();
    assert_eq!(merge_state(&f), blocked_by(expected));
    assert_eq!(merge_state(&mixed), merge_state(&f));
}
