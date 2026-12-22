//! Jobs that are skipped after a run that was cancelled.

use super::run_tests::with_checks;
use super::tests::{clean, not_clean, unknown};
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::check;
use crate::domain::fixtures::at;

/// Another label starts a second run, which cancels the first one. Jobs that
/// pull requests never run, such as a deployment, are skipped in both.
#[test]
fn a_skipped_job_leaves_a_doubt_only_if_it_was_cancelled_before() {
    use CheckState::*;
    let in_run = |run, state| Check {
        run: Some(run),
        ..check("test", state)
    };
    let again = |run| {
        let check = "test".into();
        unknown(Gap::CancelledThenSkipped { check, run })
    };
    let cases = [
        (vec![in_run(1, Skipped), in_run(2, Skipped)], clean()),
        (vec![in_run(2, Skipped)], clean()),
        (vec![in_run(1, Cancelled), in_run(2, Passed)], clean()),
        (vec![in_run(1, Cancelled), in_run(2, Skipped)], again(1)),
        // Another run passed it, before or after.
        (
            vec![in_run(1, Passed), in_run(2, Cancelled), in_run(3, Skipped)],
            clean(),
        ),
        (
            vec![in_run(1, Cancelled), in_run(2, Passed), in_run(3, Skipped)],
            clean(),
        ),
        // That run is for another pull request, or has two jobs of that name.
        (
            vec![
                Check {
                    pr: Some(2),
                    ..in_run(1, Passed)
                },
                in_run(2, Cancelled),
                in_run(3, Skipped),
            ],
            again(2),
        ),
        (
            vec![
                in_run(1, Passed),
                Check {
                    job: Some(2),
                    ..in_run(1, Skipped)
                },
                in_run(2, Cancelled),
                in_run(3, Skipped),
            ],
            again(2),
        ),
    ];
    let as_run = |run, state| Check {
        name: "ci".into(),
        ..in_run(run, state)
    };

    for (checks, expected) in cases {
        let e = Evidence {
            runs: Some(vec![
                as_run(1, Cancelled),
                as_run(2, Cancelled),
                as_run(3, Passed),
            ]),
            ..with_checks(checks)
        };
        assert_eq!(cleanliness(&e), expected, "{e:?}");
    }
}

/// With several jobs of one name, one pass doesn't show which one passed.
#[test]
fn a_pass_does_not_speak_for_two_cancelled_or_skipped_jobs_of_that_name() {
    use CheckState::*;
    let job = |run, job, state| Check {
        run: Some(run),
        job: Some(job),
        ..check("test", state)
    };
    let one = vec![job(1, 1, Passed), job(2, 2, Cancelled), job(3, 4, Skipped)];
    let two_cancelled = [one.clone(), vec![job(2, 3, Cancelled)]].concat();
    let two_skipped = [one.clone(), vec![job(3, 5, Skipped)]].concat();

    let again = |check: &str| Gap::CancelledThenSkipped {
        check: check.into(),
        run: 2,
    };
    assert_eq!(cleanliness(&with_checks(one)), clean());
    for checks in [two_cancelled, two_skipped] {
        assert_eq!(cleanliness(&with_checks(checks)), unknown(again("test")));
    }
}

/// Starting a run again doesn't show whether a failure still matters.
#[test]
fn a_failed_job_that_is_skipped_later_stays_with_a_person() {
    use CheckState::*;
    let job = |run, job, state| Check {
        run: Some(run),
        job: Some(job),
        ..check("test", state)
    };
    let maybe = || unknown(Gap::MaybeReplaced("test".into()));

    for state in [Failed, TimedOut, StartupFailure] {
        let checks = vec![job(1, 1, state), job(2, 2, Skipped)];
        assert_eq!(cleanliness(&with_checks(checks)), maybe(), "{state:?}");
    }
    // One of them ran, so the two may have traded places.
    let checks = vec![
        job(1, 1, Cancelled),
        job(1, 2, Skipped),
        job(2, 3, Skipped),
        job(2, 4, Passed),
    ];
    assert_eq!(cleanliness(&with_checks(checks)), maybe());
}

/// The cancelled attempt can be in the same run, and it can be a whole run.
#[test]
fn a_cancelled_run_that_is_skipped_later_has_to_start_again() {
    use CheckState::*;
    let again = |check: &str| {
        let check = check.into();
        unknown(Gap::CancelledThenSkipped { check, run: 1 })
    };
    let second = Check {
        attempt: Some(2),
        ..check("test", Skipped)
    };
    let e = with_checks(vec![check("test", Cancelled), second]);
    assert_eq!(cleanliness(&e), again("test"));

    let newer = Check {
        run: Some(2),
        ..check("ci", Skipped)
    };
    let e = Evidence {
        runs: Some(vec![check("ci", Cancelled), newer]),
        ..with_checks(Vec::new())
    };
    assert_eq!(cleanliness(&e), again("ci"));
}

/// Once the run was started again, its newest attempt counts.
#[test]
fn starting_a_cancelled_run_again_clears_the_doubt() {
    use CheckState::*;
    let skipped = Check {
        run: Some(2),
        ..check("test", Skipped)
    };
    let again = |state| Check {
        attempt: Some(2),
        at: Some(at(5)),
        ..check("test", state)
    };

    let answer = cleanliness(&with_checks(vec![skipped.clone(), again(Passed)]));
    assert_eq!(answer, clean());
    let answer = cleanliness(&with_checks(vec![skipped, again(Failed)]));
    assert_eq!(answer, not_clean(Flaw::CheckFailed("test".into())));
}
