//! Two small worlds in which we know what really happened. "Clean" must never
//! contradict it.

use super::tests::proven;
use super::*;
use crate::domain::CheckState;
use crate::domain::checks::tests::check;
use crate::domain::fixtures::at;

const ALL_STATES: [CheckState; 13] = [
    CheckState::Waiting,
    CheckState::Running,
    CheckState::Passed,
    CheckState::Skipped,
    CheckState::Neutral,
    CheckState::Failed,
    CheckState::TimedOut,
    CheckState::Cancelled,
    CheckState::ActionRequired,
    CheckState::StartupFailure,
    CheckState::AwaitingApproval,
    CheckState::Stale,
    CheckState::Other,
];

fn is_idle(state: CheckState) -> bool {
    matches!(state, CheckState::Skipped | CheckState::Neutral)
}

fn is_clean(checks: Vec<Check>, runs: Vec<Check>) -> bool {
    let e = Evidence {
        checks,
        runs: Some(runs),
        required: Vec::new(),
        ..proven()
    };
    matches!(cleanliness(&e), Cleanliness::Clean(_))
}

/// Whether the last time that a job really did something, it passed. A job that
/// never did anything is fine.
fn ended_well(old: CheckState, new: CheckState) -> bool {
    let last = if is_idle(new) { old } else { new };
    is_idle(last) || last == CheckState::Passed
}

/// Two jobs with the same name, in two attempts or in two runs.
#[test]
fn clean_never_mixes_up_two_jobs_of_one_name() {
    let job = |number, (run, attempt), state| Check {
        job: Some(number),
        run: Some(run),
        attempt: Some(attempt),
        at: Some(at(number.div_ceil(2).try_into().expect("a small number"))),
        ..check("lint", state)
    };
    let mut found = Vec::new();
    for new_age in [(1, 2), (2, 1)] {
        for (a, b) in pairs(&ALL_STATES) {
            for (new_a, new_b) in pairs(&ALL_STATES) {
                let checks = vec![
                    check("build", CheckState::Passed),
                    job(1, (1, 1), a),
                    job(2, (1, 1), b),
                    job(3, new_age, new_a),
                    job(4, new_age, new_b),
                ];
                let is_fine = ended_well(a, new_a) && ended_well(b, new_b);
                if !is_fine && is_clean(checks, Vec::new()) {
                    found.push((new_age, [a, b], [new_a, new_b]));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}: {:?}", found.len(), found.first());
}

fn pairs<T: Copy>(all: &[T]) -> impl Iterator<Item = (T, T)> {
    all.iter().flat_map(|a| all.iter().map(|b| (*a, *b)))
}

/// What a job did in a run. `None` if it doesn't exist there (yet).
const JOB_STATES: [Option<CheckState>; 6] = [
    None,
    Some(CheckState::Passed),
    Some(CheckState::Failed),
    Some(CheckState::Running),
    Some(CheckState::Cancelled),
    Some(CheckState::Skipped),
];

/// Two runs of a workflow with the jobs `build` and `test`.
#[test]
fn clean_never_overlooks_a_run_or_a_job_that_does_not_exist_yet() {
    let mut found = Vec::new();
    for old_run in ALL_STATES {
        for new_run in [CheckState::Passed, CheckState::Running] {
            for second in [1, 2] {
                for (old, new) in pairs(&pairs(&JOB_STATES).collect::<Vec<_>>()) {
                    if !is_right((old_run, old), (new_run, new), second) {
                        found.push((second, (old_run, old), (new_run, new)));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{}: {:?}", found.len(), found.first());
}

type Jobs = (Option<CheckState>, Option<CheckState>);

/// Whether the answer fits a first run and one that started in this second.
fn is_right(old: (CheckState, Jobs), new: (CheckState, Jobs), second: i64) -> bool {
    let in_run = |run, second, name, state| Check {
        run: Some(run),
        at: Some(at(second)),
        job: None,
        ..check(name, state)
    };
    let jobs = |run, second, (build, test): Jobs| {
        let build = build.map(|state| in_run(run, second, "build", state));
        let test = test.map(|state| in_run(run, second, "test", state));
        build.into_iter().chain(test)
    };
    let checks: Vec<Check> = jobs(1, 1, old.1).chain(jobs(2, second, new.1)).collect();
    let runs = vec![in_run(1, 1, "ci", old.0), in_run(2, second, "ci", new.0)];
    !is_clean(checks, runs) || is_really_clean(old, new)
}

fn is_really_clean(old: (CheckState, Jobs), new: (CheckState, Jobs)) -> bool {
    use CheckState::*;
    let is_over = |state| {
        !matches!(
            state,
            Waiting | Running | AwaitingApproval | ActionRequired | Stale | Other
        )
    };
    // A job that is skipped or missing in the old run may be skipped now, even if
    // the old run was cancelled. We accept that knowingly.
    let is_fine = |was: Option<CheckState>, is: Option<CheckState>| {
        ended_well(was.unwrap_or(Skipped), is.unwrap_or(Skipped))
    };
    is_over(old.0) && is_over(new.0) && is_fine(old.1.0, new.1.0) && is_fine(old.1.1, new.1.1)
}
