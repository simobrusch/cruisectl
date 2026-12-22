//! Jobs that are skipped after a run that was cancelled.

use super::run_tests::with_checks;
use super::tests::{clean, unknown};
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::check;

/// Another label starts a second run, which cancels the first one. Jobs that
/// pull requests never run, such as a deployment, are skipped in both.
#[test]
fn a_skipped_job_is_for_a_person_only_if_it_was_cancelled_before() {
    use CheckState::*;
    let in_run = |run, state| Check {
        run: Some(run),
        ..check("test", state)
    };
    let maybe = unknown(Gap::MaybeReplaced("test".into()));
    let cases = [
        (vec![in_run(1, Skipped), in_run(2, Skipped)], clean()),
        (vec![in_run(2, Skipped)], clean()),
        (vec![in_run(1, Cancelled), in_run(2, Passed)], clean()),
        (
            vec![in_run(1, Cancelled), in_run(2, Skipped)],
            maybe.clone(),
        ),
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
            maybe.clone(),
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
            maybe,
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

    assert_eq!(cleanliness(&with_checks(one)), clean());
    for checks in [two_cancelled, two_skipped] {
        let answer = cleanliness(&with_checks(checks));
        assert_eq!(answer, unknown(Gap::MaybeReplaced("test".into())));
    }
}
