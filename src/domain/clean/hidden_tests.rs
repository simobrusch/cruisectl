//! Looks for a "clean" that hides something, in all small lists of attempts.

use jiff::Timestamp;

use super::tests::proven;
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::check;
use crate::domain::fixtures::at;

/// One check in three runs, two of them with two attempts, at four times and in
/// five states.
fn attempts() -> Vec<Check> {
    use CheckState::*;
    let mut all = Vec::new();
    for (run, attempt) in [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1)] {
        for second in [None, Some(1), Some(2), Some(3)] {
            for state in [Passed, Failed, Running, Cancelled, Skipped] {
                all.push(Check {
                    run: Some(run),
                    attempt: Some(attempt),
                    at: second.map(at),
                    job: None,
                    ..check("build", state)
                });
            }
        }
    }
    all
}

/// A later attempt of a run can't have started before an earlier one.
fn has_sensible_times(checks: &[Check]) -> bool {
    let is_odd = |old: &Check, new: &Check| {
        let has_both = old.at.is_some() && new.at.is_some();
        old.run == new.run && old.attempt < new.attempt && has_both && old.at > new.at
    };
    !checks.iter().any(|a| checks.iter().any(|b| is_odd(a, b)))
}

/// Without a time, that of a later attempt of the run is a limit.
fn latest_start(check: &Check, checks: &[Check]) -> Option<Timestamp> {
    let is_later = |new: &&Check| new.run == check.run && new.attempt > check.attempt;
    let limits = checks.iter().filter(is_later).filter_map(|new| new.at);
    check.at.or(limits.min())
}

/// Without a time, that of an earlier attempt of the run is a limit.
fn earliest_start(check: &Check, checks: &[Check]) -> Option<Timestamp> {
    let is_earlier = |old: &&Check| old.run == check.run && old.attempt < check.attempt;
    let limits = checks.iter().filter(is_earlier).filter_map(|old| old.at);
    check.at.or(limits.max())
}

fn assert_nothing_is_hidden(checks: &[&Check]) {
    let checks: Vec<Check> = checks.iter().copied().cloned().collect();
    if !has_sensible_times(&checks) {
        return;
    }
    let e = Evidence { checks, ..proven() };
    if !matches!(cleanliness(&e), Cleanliness::Clean { .. }) {
        return;
    }
    let (fine, bad): (Vec<&Check>, Vec<&Check>) = e
        .checks
        .iter()
        .partition(|check| check.state.outcome() <= Outcome::NothingToDo);
    for old in bad {
        let replaces = |new: &&Check| {
            let is_rerun = new.run == old.run && new.attempt > old.attempt;
            let limits = latest_start(old, &e.checks).zip(earliest_start(new, &e.checks));
            // First attempts of the same second are in the order of their runs.
            let is_first = old.attempt == Some(1);
            let is_later = limits.is_some_and(|(old, new)| new > old || is_first && new == old);
            let is_later = is_later || old.state == CheckState::Cancelled;
            // A rerun only starts once the run has ended.
            let mut reruns = e.checks.iter().filter(|check| check.run == old.run);
            let has_ended =
                old.state != CheckState::Running || reruns.any(|rerun| rerun.attempt > old.attempt);
            let can_replace = new.run > old.run && is_later && has_ended;
            // A cancelled job may be skipped later if another run passed it.
            let is_pass =
                |other: &&Check| other.run != old.run && other.state == CheckState::Passed;
            let is_enough = new.state == CheckState::Passed
                || old.state == CheckState::Cancelled && fine.iter().any(is_pass);
            is_enough && (is_rerun || can_replace)
        };
        assert!(fine.iter().any(replaces), "hidden: {old:?} in {e:?}");
    }
}

#[test]
fn clean_hides_nothing_that_started_after_the_pass() {
    let attempts = attempts();
    for a in &attempts {
        for b in &attempts {
            assert_nothing_is_hidden(&[a, b]);
        }
    }
}

#[test]
fn clean_hides_nothing_among_three_attempts() {
    let attempts = attempts();
    let mut random = fastrand::Rng::with_seed(0x5eed);
    let mut pick = || &attempts[random.usize(..attempts.len())];
    for _ in 0..100_000 {
        assert_nothing_is_hidden(&[pick(), pick(), pick()]);
    }
}
