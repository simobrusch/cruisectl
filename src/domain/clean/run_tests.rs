//! What reruns, workflow runs and apps mean for "clean".

use super::tests::{clean, not_clean, proven, unknown, with_check};
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::{check, required};
use crate::domain::fixtures::at;

/// A check in an attempt of the first run.
fn attempt(name: &str, attempt: u32, state: CheckState) -> Check {
    Check {
        attempt: Some(attempt),
        ..check(name, state)
    }
}

pub(super) fn with_checks(checks: Vec<Check>) -> Evidence {
    Evidence {
        checks: [proven().checks, checks].concat(),
        ..proven()
    }
}

fn with_runs(runs: Vec<Check>) -> Evidence {
    Evidence {
        runs: Some(runs),
        ..proven()
    }
}

#[test]
fn a_rerun_that_started_after_a_pass_is_never_clean() {
    let started = |run, attempt, second, state| Check {
        run: Some(run),
        attempt: Some(attempt),
        at: Some(at(second)),
        ..check("lint", state)
    };
    let failed = not_clean(Flaw::CheckFailed("lint".into()));
    let running = unknown(Gap::StillRunning("lint".into()));

    for (state, expected) in [(CheckState::Failed, failed), (CheckState::Running, running)] {
        let e = with_checks(vec![
            started(1, 1, 1, CheckState::Failed),
            started(2, 1, 5, CheckState::Passed),
            started(1, 2, 9, state),
        ]);
        assert_eq!(cleanliness(&e), expected);
    }
}

#[test]
fn a_failure_that_a_newer_run_skipped_is_for_a_person() {
    let skipped = Check {
        run: Some(2),
        at: Some(at(2)),
        ..check("lint", CheckState::Skipped)
    };
    let e = with_checks(vec![check("lint", CheckState::Failed), skipped]);

    assert_eq!(cleanliness(&e), unknown(Gap::MaybeReplaced("lint".into())));
}

#[test]
fn a_failure_is_for_a_person_if_only_some_jobs_of_that_name_ran_again() {
    let job = |job, check| Check {
        job: Some(job),
        ..check
    };
    let e = with_checks(vec![
        job(1, attempt("lint", 1, CheckState::Failed)),
        job(2, attempt("lint", 1, CheckState::Passed)),
        job(3, attempt("lint", 2, CheckState::Passed)),
    ]);

    assert_eq!(cleanliness(&e), unknown(Gap::MaybeReplaced("lint".into())));
}

#[test]
fn a_cancelled_matrix_that_ran_later_is_for_a_person() {
    use CheckState::*;
    let cancelled = attempt("test", 1, Cancelled);
    let linux = |number, state| attempt("test (linux)", number, state);
    let mac = |state| attempt("test (mac)", 2, state);
    let maybe = unknown(Gap::MaybeReplaced("test".into()));
    let flaw = not_clean(Flaw::CheckCancelled("test".into()));
    let cancelled_in_run = not_clean(Flaw::CheckCancelled("test".into()));
    let newer_run = Check {
        run: Some(2),
        ..linux(1, Passed)
    };
    let other_pr = Check {
        pr: Some(2),
        ..newer_run.clone()
    };
    let cases = [
        (vec![linux(2, Passed), mac(Passed)], maybe.clone()),
        (vec![newer_run], maybe),
        (vec![], flaw.clone()),
        // Not newer, not all passed, not the same pull request or name.
        (vec![linux(1, Passed)], flaw.clone()),
        (vec![linux(2, Passed), mac(Skipped)], flaw.clone()),
        (vec![other_pr], cancelled_in_run),
        (vec![attempt("test-e2e (linux)", 2, Passed)], flaw),
    ];

    for (jobs, expected) in cases {
        let e = with_checks([vec![cancelled.clone()], jobs].concat());
        assert_eq!(cleanliness(&e), expected, "{e:?}");
    }
}

#[test]
fn a_failed_matrix_name_stays_a_flaw() {
    let e = with_checks(vec![
        attempt("test", 1, CheckState::Failed),
        attempt("test (linux)", 2, CheckState::Passed),
    ]);

    assert_eq!(cleanliness(&e), not_clean(Flaw::CheckFailed("test".into())));
}

/// `build` has passed, and `test` needs it, so it doesn't exist yet.
#[test]
fn a_run_that_is_not_finished_can_still_bring_new_jobs() {
    use CheckState::*;
    let ci = || String::from("ci");
    let cases = [
        (Running, unknown(Gap::StillRunning(ci()))),
        (Waiting, unknown(Gap::StillRunning(ci()))),
        (Stale, unknown(Gap::CheckStale(ci()))),
        (AwaitingApproval, unknown(Gap::ApprovalPending(ci()))),
        (Other, unknown(Gap::CheckUnclear(ci()))),
        (StartupFailure, not_clean(Flaw::CheckFailed(ci()))),
        (Cancelled, not_clean(Flaw::CheckCancelled(ci()))),
        (Passed, clean()),
        (Skipped, clean()),
    ];

    for (state, expected) in cases {
        let e = with_runs(vec![check("ci", state)]);
        assert_eq!(cleanliness(&e), expected, "{state:?}");
    }
}

#[test]
fn unknown_runs_leave_a_doubt() {
    let e = Evidence {
        runs: None,
        ..proven()
    };

    let expected = unknown(Gap::SourceFailed("workflow runs".into()));
    assert_eq!(cleanliness(&e), expected);
}

#[test]
fn a_cancelled_run_is_replaced_by_a_newer_one() {
    let newer = Check {
        run: Some(2),
        at: Some(at(2)),
        ..check("ci", CheckState::Passed)
    };
    let e = with_runs(vec![check("ci", CheckState::Cancelled), newer]);

    assert_eq!(cleanliness(&e), clean());
}

#[test]
fn a_run_adds_no_flaw_to_that_of_its_own_check() {
    let e = Evidence {
        runs: Some(vec![check("ci", CheckState::Failed)]),
        ..with_check(check("lint", CheckState::Failed))
    };

    assert_eq!(cleanliness(&e), not_clean(Flaw::CheckFailed("lint".into())));
}

/// Or the loop would start the cancelled run again for nothing.
#[test]
fn a_replaced_run_is_not_named_beside_the_failure_of_the_newer_one() {
    use CheckState::*;
    let in_run = |run, name: &str, state| Check {
        run: Some(run),
        ..check(name, state)
    };
    for old in [Cancelled, Failed, StartupFailure] {
        let e = Evidence {
            runs: Some(vec![in_run(1, "ci", old), in_run(2, "ci", Failed)]),
            ..with_check(in_run(2, "lint", Failed))
        };
        let expected = not_clean(Flaw::CheckFailed("lint".into()));
        assert_eq!(cleanliness(&e), expected, "{old:?}");
    }
}

#[test]
fn a_passed_run_is_no_check_that_ran() {
    let e = Evidence {
        checks: Vec::new(),
        required: Vec::new(),
        ..with_runs(vec![check("ci", CheckState::Passed)])
    };

    assert_eq!(cleanliness(&e), unknown(Gap::NoCheckRan));
}

#[test]
fn only_the_named_app_satisfies_a_required_check() {
    let build = || String::from("build");
    let cases = [
        (None, None, clean()),
        (None, Some(1), clean()),
        (Some(1), Some(1), clean()),
        (Some(1), Some(2), unknown(Gap::RequiredMissing(build()))),
        (Some(1), None, unknown(Gap::RequiredAppUnknown(build()))),
    ];

    for (wanted, app, expected) in cases {
        let of_app = Check {
            app,
            ..check("build", CheckState::Passed)
        };
        let e = Evidence {
            checks: vec![of_app],
            required: vec![Required {
                name: build(),
                app: wanted,
            }],
            ..proven()
        };
        assert_eq!(cleanliness(&e), expected, "{wanted:?} {app:?}");
    }
}

#[test]
fn clean_names_the_commit_that_it_holds_for() {
    let e = Evidence {
        head: Sha("0f0f0f".into()),
        ..proven()
    };

    assert_eq!(cleanliness(&e), Cleanliness::Clean(Sha("0f0f0f".into())));
}

#[test]
fn a_required_check_that_was_maybe_replaced_is_not_called_missing() {
    let e = Evidence {
        required: vec![required("test")],
        ..with_checks(vec![
            attempt("test", 1, CheckState::Cancelled),
            attempt("test (linux)", 2, CheckState::Passed),
        ])
    };

    assert_eq!(cleanliness(&e), unknown(Gap::MaybeReplaced("test".into())));
}

/// In two attempts, jobs of one name can trade places.
#[test]
fn same_named_jobs_that_trade_places_are_never_clean() {
    use CheckState::*;
    let states = [Passed, Failed, Cancelled, Skipped, Neutral];
    let mut all = Vec::new();
    for a in states {
        for b in states {
            all.push([a, b]);
        }
    }
    let job = |number, attempt_number, state| Check {
        job: Some(number),
        ..attempt("lint", attempt_number, state)
    };
    for old in &all {
        for new in &all {
            let e = with_checks(vec![
                job(1, 1, old[0]),
                job(2, 1, old[1]),
                job(3, 2, new[0]),
                job(4, 2, new[1]),
            ]);
            let is_failed = |state| matches!(state, Failed | Cancelled);
            let has_failed = old.iter().any(|state| is_failed(*state));
            let has_skipped = new.iter().any(|state| matches!(state, Skipped | Neutral));
            let answer = cleanliness(&e);
            if new.iter().any(|state| is_failed(*state)) {
                assert!(matches!(answer, Cleanliness::NotClean { .. }), "{e:?}");
            } else if has_failed && has_skipped {
                let has_run = new.contains(&Passed);
                let is_for_person = old.contains(&Failed) || has_run;
                let again = Gap::CancelledThenSkipped {
                    check: "lint".into(),
                    run: 1,
                };
                let again = (old.contains(&Cancelled) && !has_run).then_some(again);
                let maybe = is_for_person.then(|| Gap::MaybeReplaced("lint".into()));
                let gaps = maybe.into_iter().chain(again).collect();
                assert_eq!(answer, Cleanliness::Unknown(gaps), "{e:?}");
            } else {
                assert_eq!(answer, clean(), "{e:?}");
            }
        }
    }
}

#[test]
fn a_failure_that_only_its_own_run_can_clear_names_that_run() {
    let changes: [fn(Check) -> Check; 2] = [
        |check| Check {
            event: Some("push".into()),
            pr: None,
            ..check
        },
        |check| Check {
            event: Some("workflow_dispatch".into()),
            ..check
        },
    ];
    let failed = check("lint", CheckState::Failed);
    let passed = |run, attempt| Check {
        run: Some(run),
        attempt: Some(attempt),
        at: Some(at(5)),
        ..check("lint", CheckState::Passed)
    };
    let in_run = Flaw::FailedInRun {
        check: "lint".into(),
        workflow: Some("ci".into()),
        run: 1,
    };

    for change in changes {
        let alone = with_checks(vec![change(failed.clone())]);
        let expected = not_clean(Flaw::CheckFailed("lint".into()));
        assert_eq!(cleanliness(&alone), expected);

        let checks = [failed.clone(), passed(2, 1)].map(change);
        let runs = [
            Check {
                name: "ci".into(),
                ..checks[0].clone()
            },
            Check {
                name: "ci".into(),
                ..checks[1].clone()
            },
        ];
        let e = Evidence {
            runs: Some(runs.to_vec()),
            ..with_checks(checks.to_vec())
        };
        assert_eq!(cleanliness(&e), not_clean(in_run.clone()));

        let rerun = [failed.clone(), passed(2, 1), passed(1, 2)].map(change);
        assert_eq!(cleanliness(&with_checks(rerun.to_vec())), clean());
    }
}
