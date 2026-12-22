//! Which checks count. A pass must never hide a failure.

use super::newest;
use super::tests::check;
use super::*;
use crate::domain::fixtures::at;

/// The check `build` in a run and attempt that started at this second.
fn build(run: u64, attempt: u32, second: i64, state: CheckState) -> Check {
    Check {
        run: Some(run),
        attempt: Some(attempt),
        at: Some(at(second)),
        job: None,
        ..check("build", state)
    }
}

/// The states that count, which must not depend on the order.
fn counted(checks: &[Check]) -> Vec<CheckState> {
    let mut mixed = checks.to_vec();
    mixed.reverse();
    let counted = newest(checks.to_vec());

    assert_eq!(newest(mixed), counted);
    let mut states: Vec<_> = counted.iter().map(|check| check.state).collect();
    states.sort();
    states
}

#[test]
fn the_newest_attempt_counts() {
    use CheckState::*;
    for (old, new) in [(Failed, Passed), (Passed, Failed), (Passed, Waiting)] {
        // Within a run the attempt decides, even without a time.
        let rerun = Check {
            at: None,
            ..build(1, 2, 0, new)
        };
        assert_eq!(counted(&[build(1, 1, 5, old), rerun]), [new]);
        assert_eq!(counted(&[build(1, 3, 5, old), build(2, 1, 6, new)]), [new]);
    }
}

#[test]
fn a_rerun_of_an_older_run_is_not_hidden_by_a_newer_run() {
    use CheckState::*;
    for (rerun, both) in [(Failed, [Passed, Failed]), (Running, [Running, Passed])] {
        let checks = [
            build(1, 1, 1, Failed),
            build(2, 1, 5, Passed),
            build(1, 2, 9, rerun),
        ];
        assert_eq!(counted(&checks), both);
    }
}

#[test]
fn between_runs_both_times_have_to_be_known_and_in_order() {
    use CheckState::*;
    let old = build(1, 1, 5, Failed);
    let new = build(2, 1, 6, Passed);
    let without_time = |check: &Check| Check {
        at: None,
        ..check.clone()
    };

    assert_eq!(counted(&[old.clone(), new.clone()]), [Passed]);
    let pairs = [
        [without_time(&old), new.clone()],
        [old.clone(), without_time(&new)],
        [old, build(2, 1, 4, Passed)],
    ];
    for pair in pairs {
        assert_eq!(counted(&pair), [Passed, Failed]);
    }
}

/// GitHub gives whole seconds, and the higher number was created later.
#[test]
fn runs_that_start_in_the_same_second_are_in_the_order_of_their_numbers() {
    use CheckState::*;
    let new = build(2, 1, 5, Passed);

    assert_eq!(counted(&[build(1, 1, 5, Failed), new.clone()]), [Passed]);
    // A rerun may have started after the newer run.
    let rerun = build(1, 2, 5, Failed);
    assert_eq!(counted(&[rerun, new]), [Passed, Failed]);
}

#[test]
fn a_cancelled_first_attempt_is_replaced_without_a_time() {
    use CheckState::*;
    let without_time = |check| Check { at: None, ..check };
    let new = without_time(build(2, 1, 5, Passed));

    let cancelled = without_time(build(1, 1, 5, Cancelled));
    assert_eq!(counted(&[cancelled, new.clone()]), [Passed]);
    let rerun = without_time(build(1, 2, 5, Cancelled));
    assert_eq!(counted(&[rerun, new]), [Passed, Cancelled]);
}

/// Or it would pass the failure on to a run that started before it.
#[test]
fn a_cancelled_attempt_does_not_replace_a_failure() {
    use CheckState::*;
    let failed = build(1, 1, 1, Failed);
    let cancelled = build(1, 2, 2, Cancelled);
    let both = [failed.clone(), cancelled.clone()];
    assert_eq!(counted(&both), [Failed, Cancelled]);

    let passed = build(1, 3, 3, Passed);
    assert_eq!(counted(&[failed, cancelled, passed]), [Passed]);
    let twice = [build(1, 1, 1, Cancelled), build(1, 2, 2, Cancelled)];
    assert_eq!(counted(&twice), [Cancelled]);
}

#[test]
fn a_newer_run_replaces_only_what_is_finished() {
    use CheckState::*;
    let after = |old| counted(&[build(1, 1, 1, old), build(2, 1, 2, Passed)]);

    for old in [Passed, Skipped, Failed, TimedOut, StartupFailure, Cancelled] {
        assert_eq!(after(old), [Passed], "{old:?}");
    }
    for old in [
        Waiting,
        Running,
        ActionRequired,
        AwaitingApproval,
        Stale,
        Other,
    ] {
        assert_eq!(after(old).len(), 2, "{old:?}");
    }
}

#[test]
fn a_run_only_replaces_one_of_the_same_pr_that_nobody_started_by_hand() {
    use CheckState::*;
    let change: [fn(Check) -> Check; 3] = [
        |check| Check { pr: None, ..check },
        |check| Check {
            pr: check.run.and_then(|run| run.try_into().ok()),
            ..check
        },
        |check| Check {
            event: Some("workflow_dispatch".into()),
            ..check
        },
    ];

    for change in change {
        let runs = [build(1, 1, 1, Failed), build(2, 1, 2, Passed)].map(change);
        assert_eq!(counted(&runs), [Passed, Failed]);
        // A rerun is the same run, whoever started it.
        let attempts = [build(1, 1, 1, Failed), build(1, 2, 2, Passed)].map(change);
        assert_eq!(counted(&attempts), [Passed]);
    }
}

#[test]
fn two_jobs_with_the_same_name_in_one_attempt_both_count() {
    use CheckState::*;
    let jobs = [build(1, 1, 1, Failed), build(1, 1, 9, Passed)];

    assert_eq!(counted(&jobs), [Passed, Failed]);
}

/// Only one of the two jobs ran again, and nobody can tell which.
#[test]
fn one_new_job_does_not_replace_two_old_ones() {
    use CheckState::*;
    let old = [build(1, 1, 1, Failed), build(1, 1, 1, Passed)];
    let new = build(1, 2, 2, Passed);

    let after_one = [&old[..], std::slice::from_ref(&new)].concat();
    assert_eq!(counted(&after_one), [Passed, Passed, Failed]);
    let after_both = [&old[..], &[new.clone(), new]].concat();
    assert_eq!(counted(&after_both), [Passed, Passed]);
}

#[test]
fn a_job_that_is_skipped_both_times_does_not_keep_the_old_attempt() {
    use CheckState::*;
    let new = [build(1, 2, 2, Passed), build(1, 2, 2, Skipped)];
    let after = |old| [&[build(1, 1, 1, old), build(1, 1, 1, Skipped)], &new[..]].concat();

    assert_eq!(counted(&after(Passed)), [Passed, Skipped]);
    // Otherwise nobody knows whether the jobs traded places.
    assert_eq!(counted(&after(Failed)), [Passed, Skipped, Failed]);
    assert_eq!(counted(&after(Running)), [Running, Passed, Skipped]);
}

/// The one that passed may be the one that was skipped before.
#[test]
fn one_new_job_does_not_replace_a_failed_and_a_skipped_one() {
    use CheckState::*;
    let checks = [
        build(1, 1, 1, Failed),
        build(1, 1, 1, Skipped),
        build(1, 2, 2, Passed),
    ];

    assert_eq!(counted(&checks), [Passed, Skipped, Failed]);
}

#[test]
fn a_job_that_was_read_in_two_states_counts_once_with_the_more_doubtful_one() {
    use CheckState::*;
    for (doubtful, other) in [(Running, Passed), (Failed, Passed), (Running, Failed)] {
        let read = |state| Check {
            job: Some(7),
            ..build(1, 1, 1, state)
        };
        assert_eq!(counted(&[read(doubtful), read(other)]), [doubtful]);
        // It is one job, so one new job replaces it.
        let checks = [read(doubtful), read(other), build(1, 2, 2, Passed)];
        assert_eq!(counted(&checks), [Passed]);
    }
}

#[test]
fn a_skipped_check_does_not_replace_a_failure() {
    use CheckState::*;
    for skipped in [Skipped, Neutral] {
        let checks = [build(1, 1, 1, Failed), build(2, 1, 2, skipped)];
        assert_eq!(counted(&checks), [skipped, Failed]);
    }
}

#[test]
fn a_pass_from_elsewhere_does_not_hide_a_failure() {
    let failed = build(1, 1, 1, CheckState::Failed);
    let passed = build(2, 1, 2, CheckState::Passed);
    let others = [
        Check {
            name: "test".into(),
            ..passed.clone()
        },
        // The name of the workflow stays the same.
        Check {
            workflow_id: Some(2),
            ..passed.clone()
        },
        Check {
            event: Some("push".into()),
            ..passed.clone()
        },
        Check {
            app: Some(2),
            ..passed
        },
    ];

    for other in others {
        assert_eq!(newest(vec![failed.clone(), other]).len(), 2);
    }
}

#[test]
fn the_name_of_the_workflow_does_not_matter() {
    let renamed = Check {
        workflow: None,
        ..build(1, 2, 2, CheckState::Passed)
    };

    let checks = [build(1, 1, 1, CheckState::Failed), renamed];
    assert_eq!(counted(&checks), [CheckState::Passed]);
}

#[test]
fn checks_of_an_unknown_origin_both_stay() {
    let forget: [fn(Check) -> Check; 5] = [
        |check| Check { app: None, ..check },
        |check| Check { run: None, ..check },
        |check| Check {
            attempt: None,
            ..check
        },
        |check| Check {
            workflow_id: None,
            ..check
        },
        |check| Check {
            event: None,
            ..check
        },
    ];
    let failed = build(1, 1, 1, CheckState::Failed);
    let passed = build(1, 2, 2, CheckState::Passed);

    for forget in forget {
        let both = vec![forget(failed.clone()), forget(passed.clone())];
        assert_eq!(newest(both).len(), 2);
        let old_only = vec![forget(failed.clone()), passed.clone()];
        assert_eq!(newest(old_only).len(), 2);
    }
}
