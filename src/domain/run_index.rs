//! Which runs belong to a pull request, and which of them still count.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;

use super::{Check, CheckState, Gap, Pr, PrId, Run, RunState, Snapshot, newest};

/// Repo, series and branch.
type Series<'a> = (&'a str, &'a str, &'a str);
/// When a run started, its ID, and whether it passed or failed.
type End = (Timestamp, u64, bool);

/// The runs of a snapshot, prepared for many questions about them.
pub struct RunIndex<'a> {
    by_pr: HashMap<&'a PrId, Vec<&'a Run>>,
    /// Runs that name no pull request, by repo and then by branch.
    by_branch: HashMap<&'a str, HashMap<&'a str, Vec<&'a Run>>>,
    siblings: HashMap<Series<'a>, Vec<&'a Run>>,
}

impl<'a> RunIndex<'a> {
    pub fn new(s: &'a Snapshot) -> Self {
        let mut index = Self {
            by_pr: HashMap::new(),
            by_branch: HashMap::new(),
            siblings: HashMap::new(),
        };
        for run in &s.runs {
            match &run.pr {
                Some(id) => index.by_pr.entry(id).or_default().push(run),
                None => {
                    let branches = index.by_branch.entry(&run.repo).or_default();
                    branches.entry(&run.branch).or_default().push(run);
                }
            }
            let siblings = index.siblings.entry(series(run)).or_default();
            siblings.push(run);
        }
        index
    }

    /// The runs of a pull request, replaced ones included. A run belongs to the
    /// pull request that it names, or else to the one with its branch. The branch
    /// can go on after a pull request has ended, which is not about it any more.
    pub fn runs_of(&self, pr: &Pr) -> impl Iterator<Item = &'a Run> {
        let named = self.by_pr.get(&pr.id);
        let branches = self.by_branch.get(pr.id.repo.as_str());
        let others = branches.and_then(|branches| branches.get(pr.branch.as_str()));
        let end = pr.state.ended();
        let is_later = move |run: &Run| end.is_some_and(|end| run.at > end) && run.head != pr.head;
        let others = others.into_iter().flatten().copied();
        let others = others.filter(move |run| !is_later(run));
        named.into_iter().flatten().copied().chain(others)
    }

    /// Whether a newer run of the same workflow on the same branch replaces this
    /// one. A failure is only replaced by a newer pass or failure, so it counts
    /// until the workflow has come to an end again. A run keeps its ID when it is
    /// started again, so an older one never replaces a newer one: it is about an
    /// older commit.
    pub fn is_superseded(&self, run: &Run) -> bool {
        let siblings = self.siblings.get(&series(run));
        siblings.into_iter().flatten().any(|new| replaces(new, run))
    }

    /// The runs of a pull request: those that count, and those that were replaced.
    /// Only its own can replace each other, since another one can have the same
    /// branch, and the branch can go on after the end.
    pub fn sorted_runs_of(&self, pr: &Pr) -> (Vec<&'a Run>, Vec<&'a Run>) {
        let runs: Vec<&Run> = self.runs_of(pr).collect();
        let is_replaced = |run: &&Run| {
            let mut own = runs.iter().filter(|new| series(new) == series(run));
            own.any(|new| replaces(new, run)) || is_replaced_by_check(pr, run, &runs)
        };
        let (replaced, current) = runs.iter().partition(|run| is_replaced(run));
        (current, replaced)
    }

    /// The checks of a pull request that belong to none of its known runs. Only the
    /// newest runs of a repo are read, and other services have none.
    pub fn other_checks(&self, pr: &Pr) -> Vec<Check> {
        self.others_of(pr, newest(pr.checks.clone()))
    }

    fn others_of(&self, pr: &Pr, mut checks: Vec<Check>) -> Vec<Check> {
        let known: HashSet<u64> = self.runs_of(pr).map(|run| run.id).collect();
        checks.retain(|check| !check.run.is_some_and(|run| known.contains(&run)));
        checks
    }

    /// The state of each job of a pull request that counts, and of its other checks,
    /// with the time of its run. Whoever says how the checks stand asks here, so that
    /// no two places disagree.
    pub fn check_states(&self, pr: &Pr) -> Vec<(RunState, Option<Timestamp>)> {
        let checks = newest(pr.checks.clone());
        let (runs, _) = self.sorted_runs_of(pr);
        let of_runs = runs.into_iter().flat_map(|run| {
            let jobs = run.known_jobs().iter().map(|job| job.state);
            let mut states: Vec<_> = jobs.collect();
            // Many jobs are only read once somebody looks at their run. What counts
            // must not depend on that, and the pull request names them too.
            if states.is_empty() {
                let own = checks.iter().filter(|check| is_job_of(check, run));
                states = own.map(|check| check.state.into()).collect();
            }
            // The run counts as a job itself if none of them says how it stands. Jobs
            // are only listed once they exist.
            if !states.iter().any(|job| is_told_by(run.state, *job)) {
                states.push(run.state);
            }
            states.into_iter().map(|state| (state, Some(run.at)))
        });
        let mut states: Vec<_> = of_runs.collect();
        let others = self.others_of(pr, checks).into_iter();
        states.extend(others.map(|check| (check.state.into(), check.at)));
        states
    }

    pub fn has_failed_checks(&self, pr: &Pr) -> bool {
        let states = self.check_states(pr);
        states.iter().any(|(state, _)| state.has_failed())
    }
}

/// Whether the check is a job of the run, at the attempt that is known. GitHub doesn't
/// name the attempt of a check, so an earlier one is also known by its start.
fn is_job_of(check: &Check, run: &Run) -> bool {
    let is_of_attempt = check.attempt.is_none_or(|attempt| attempt == run.attempt);
    let is_since_its_start = check.at.is_none_or(|at| at >= run.at);
    check.run == Some(run.id) && is_of_attempt && is_since_its_start
}

/// Whether a job in the state `job` shows that its run is in the state `run`.
fn is_told_by(run: RunState, job: RunState) -> bool {
    match run {
        RunState::Passed | RunState::Neutral | RunState::Skipped => true,
        run if run.has_failed() => job.has_failed(),
        run if run.may_go_on() => job.may_go_on(),
        run => job == run,
    }
}

/// Whether a run of the same series replaces another one. A workflow can do something
/// else for each event, so on the same commit both count, as they do on GitHub.
fn replaces(new: &Run, run: &Run) -> bool {
    let is_finished = new.state == RunState::Passed || new.state.has_failed();
    let is_beside = new.head == run.head && new.event != run.event;
    !is_beside && is_outdone_by((new.at, new.id, is_finished), run)
}

fn is_outdone_by((at, id, is_finished): End, run: &Run) -> bool {
    let is_newer = at >= run.at && id > run.id;
    is_newer && (is_finished || !run.state.has_failed())
}

/// The same by a run that isn't `known`, as only the newest ones are read. The checks
/// of the newest commit still tell how it went.
fn is_replaced_by_check(pr: &Pr, run: &Run, known: &[&Run]) -> bool {
    if run.head == pr.head {
        return false;
    }
    let mut later: HashMap<u64, Vec<&Check>> = HashMap::new();
    for check in &pr.checks {
        let is_same_workflow = check
            .workflow_id
            .is_some_and(|x| x.to_string() == run.series);
        let id = check.run.filter(|id| known.iter().all(|run| run.id != *id));
        if let Some(id) = id.filter(|_| is_same_workflow) {
            later.entry(id).or_default().push(check);
        }
    }
    // A job that nobody has seen may still go on.
    let is_cut = |gap: &Gap| matches!(gap, Gap::MoreThanWeRead(_));
    let is_cut = pr.clean.gaps().iter().any(is_cut);
    later.into_iter().any(|(id, checks)| {
        let at = checks.iter().filter_map(|check| check.at).max();
        let is_finished = !is_cut && has_result(&checks);
        at.is_some_and(|at| is_outdone_by((at, id, is_finished), run))
    })
}

/// Whether the run of these checks has passed or failed. One that was cancelled or
/// skipped tells nothing.
fn has_result(checks: &[&Check]) -> bool {
    use CheckState::{Cancelled, Failed, Neutral, Passed, Skipped, StartupFailure, TimedOut};
    let has = |state| checks.iter().any(|check| check.state == state);
    let is_over = |check: &&Check| {
        let skipped = [Cancelled, Neutral, Skipped];
        let ended = [Failed, Passed, StartupFailure, TimedOut];
        skipped.contains(&check.state) || ended.contains(&check.state)
    };
    let has_failed = has(Failed) || has(TimedOut) || has(StartupFailure);
    checks.iter().all(is_over) && (has_failed || has(Passed) && !has(Cancelled))
}

fn series(run: &Run) -> Series<'_> {
    (&run.repo, &run.series, &run.branch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::checks::tests::check;
    use crate::domain::fixtures::*;
    use crate::domain::{Cleanliness, PrState, Sha};

    fn runs_of(pr: &Pr, runs: Vec<Run>) -> Vec<u64> {
        let s = Snapshot { runs, ..snapshot() };
        let index = RunIndex::new(&s);
        index.runs_of(pr).map(|run| run.id).collect()
    }

    #[test]
    fn a_run_belongs_to_the_pr_it_names_or_else_to_that_of_its_branch() {
        let on_branch = |id, pr| Run {
            branch: "feat/card-1".into(),
            pr,
            ..run(id, RunState::Passed)
        };
        let elsewhere = Run {
            repo: "shop/web".into(),
            ..on_branch(3, None)
        };
        let named = Run {
            pr: Some(pr_id(1)),
            ..run(4, RunState::Passed)
        };
        let runs = vec![
            on_branch(1, None),
            on_branch(2, Some(pr_id(2))),
            elsewhere,
            named,
        ];

        assert_eq!(runs_of(&pr(1), runs.clone()), [4, 1]);
        assert_eq!(runs_of(&pr(2), runs), [2]);
    }

    /// Such as `develop`, which goes into `main` again and again.
    #[test]
    fn later_runs_of_its_branch_are_not_of_a_pr_that_has_ended() {
        let of = |id, second, head: &str| Run {
            at: at(second),
            head: Sha(head.into()),
            branch: "feat/card-1".into(),
            ..run(id, RunState::Failed)
        };
        let named = Run {
            pr: Some(pr_id(1)),
            ..of(4, 9, "bbb")
        };
        // The third is its own, started once more.
        let runs = vec![of(1, 4, "aaa"), of(2, 6, "bbb"), of(3, 7, "aaa"), named];
        let with = |state| Pr {
            head: Sha("aaa".into()),
            state,
            ..pr(1)
        };

        for state in [PrState::Merged(at(5)), PrState::Closed(at(5))] {
            assert_eq!(runs_of(&with(state), runs.clone()), [4, 1, 3], "{state:?}");
        }
        assert_eq!(runs_of(&with(PrState::Open), runs), [4, 1, 2, 3]);
    }

    /// The runs of `pr`: those that count, and those that were replaced.
    fn sorted(pr: &Pr, runs: &[Run]) -> (Vec<u64>, Vec<u64>) {
        let runs = runs.to_vec();
        let s = Snapshot { runs, ..snapshot() };
        let (current, replaced) = RunIndex::new(&s).sorted_runs_of(pr);
        let ids = |runs: Vec<&Run>| runs.iter().map(|run| run.id).collect();
        (ids(current), ids(replaced))
    }

    #[test]
    fn only_the_runs_of_a_pr_replace_each_other() {
        let of = |id, second, pr| Run {
            at: at(second),
            branch: "feat/card-1".into(),
            head: Sha(format!("c{id}")),
            pr,
            ..run(id, RunState::Passed)
        };
        let own = || Some(pr_id(1));
        let runs = [of(1, 1, own()), of(2, 2, own()), of(3, 3, Some(pr_id(2)))];
        assert_eq!(sorted(&pr(1), &runs), (vec![2], vec![1]));

        let merged = Pr {
            state: PrState::Merged(at(5)),
            ..pr(1)
        };
        let runs = [of(1, 1, own()), of(4, 9, None)];
        assert_eq!(sorted(&merged, &runs), (vec![1], vec![]));
    }

    #[test]
    fn a_check_of_an_unknown_run_replaces_a_run_of_an_older_commit() {
        use CheckState::*;
        let old = |state| Run {
            at: at(5),
            head: Sha("aaa".into()),
            series: "7".into(),
            pr: Some(pr_id(1)),
            ..run(10, state)
        };
        let new = |state| Check {
            workflow_id: Some(7),
            run: Some(11),
            at: Some(at(6)),
            ..check("test", state)
        };
        let with = |checks: &[Check]| Pr {
            head: Sha("bbb".into()),
            checks: checks.to_vec(),
            ..pr(1)
        };
        let is_replaced = |pr: &Pr, run: Run| sorted(pr, &[run]).1 == [10];

        for (states, replaces_failure) in [
            (&[Passed][..], true),
            (&[Failed], true),
            (&[TimedOut, Cancelled], true),
            (&[StartupFailure], true),
            (&[Passed, Skipped, Neutral], true),
            (&[Passed, Running], false),
            (&[Failed, Waiting], false),
            (&[Passed, Cancelled], false),
            (&[Skipped], false),
        ] {
            let checks: Vec<_> = states.iter().map(|state| new(*state)).collect();
            let pr = with(&checks);
            let of_failure = is_replaced(&pr, old(RunState::Failed));
            assert_eq!(of_failure, replaces_failure, "{states:?}");
            assert!(is_replaced(&pr, old(RunState::Passed)), "{states:?}");
        }

        let passed = || new(Passed);
        let failure = || old(RunState::Failed);
        let others = [
            Check {
                workflow_id: Some(8),
                ..passed()
            },
            Check {
                workflow_id: None,
                ..passed()
            },
            Check {
                run: Some(9),
                ..passed()
            },
            Check {
                run: None,
                ..passed()
            },
            Check {
                at: Some(at(4)),
                ..passed()
            },
            Check {
                at: None,
                ..passed()
            },
        ];
        for other in others {
            assert!(
                !is_replaced(&with(std::slice::from_ref(&other)), failure()),
                "{other:?}"
            );
        }
        let of_head = Pr {
            head: Sha("aaa".into()),
            ..with(&[passed()])
        };
        assert!(!is_replaced(&of_head, failure()));
        let cut = Pr {
            clean: Cleanliness::Unknown(vec![Gap::MoreThanWeRead("checks".into())]),
            ..with(&[passed()])
        };
        assert!(!is_replaced(&cut, failure()), "a job may still run");
        // What is known about a run says more than its checks.
        let running = Run {
            at: at(6),
            id: 11,
            ..old(RunState::Running)
        };
        let sorted = sorted(&with(&[passed()]), &[failure(), running]);
        assert_eq!(sorted, (vec![10, 11], vec![]));
    }

    /// It can get another name, and that of another one.
    #[test]
    fn the_name_of_a_workflow_does_not_say_what_replaces_what() {
        let of = |id, state, workflow: &str, series: &str| Run {
            workflow: workflow.into(),
            series: series.into(),
            ..run(id, state)
        };
        let s = Snapshot {
            runs: vec![
                of(1, RunState::Failed, "Build", "7"),
                of(2, RunState::Failed, "CI", "8"),
                of(3, RunState::Passed, "CI", "7"),
            ],
            ..snapshot()
        };
        let index = RunIndex::new(&s);

        let replaced = [0, 1, 2].map(|run| index.is_superseded(&s.runs[run]));
        assert_eq!(replaced, [true, false, false]);
    }

    #[test]
    fn only_a_newer_end_replaces_a_failure() {
        use RunState::*;
        for (old, new, replaced) in [
            (Failed, Running, false),
            (Failed, Cancelled, false),
            (Failed, Passed, true),
            (Failed, Failed, true),
            (Failed, Skipped, false),
            (Failed, TimedOut, true),
            (TimedOut, ActionRequired, false),
            (StartupFailure, Passed, true),
            (Passed, Running, true),
            (Running, Queued, true),
        ] {
            let s = Snapshot {
                runs: vec![run(1, old), run(2, new)],
                ..snapshot()
            };
            let index = RunIndex::new(&s);

            assert_eq!(index.is_superseded(&s.runs[0]), replaced, "{old:?} {new:?}");
            assert!(!index.is_superseded(&s.runs[1]));
        }
    }

    /// Such as a workflow that runs for a push and for the pull request too. They can
    /// do different things, and GitHub counts both.
    #[test]
    fn a_pass_does_not_hide_the_failure_of_another_event_on_the_same_commit() {
        let of = |id, state, event: &str, head: &str| Run {
            event: event.into(),
            head: Sha(head.into()),
            pr: Some(pr_id(1)),
            ..run(id, state)
        };
        let failed = of(1, RunState::Failed, "push", "aaa");
        let passed = |event, head| of(2, RunState::Passed, event, head);
        let pr = Pr {
            head: Sha("aaa".into()),
            ..pr(1)
        };

        for (new, is_replaced) in [
            (passed("pull_request", "aaa"), false),
            // It can have other inputs.
            (passed("workflow_dispatch", "aaa"), false),
            (passed("schedule", "aaa"), false),
            (passed("push", "aaa"), true),
            (passed("pull_request", "bbb"), true),
            (passed("push", "bbb"), true),
        ] {
            let why = format!("{} at {}", new.event, new.head.0);
            let s = Snapshot {
                runs: vec![failed.clone(), new],
                ..snapshot()
            };
            let index = RunIndex::new(&s);
            assert_eq!(index.is_superseded(&s.runs[0]), is_replaced, "{why}");
            assert_eq!(index.has_failed_checks(&pr), !is_replaced, "{why}");
            assert_eq!(index.sorted_runs_of(&pr).1.len() == 1, is_replaced, "{why}");
        }
    }

    /// A run keeps its ID and its commit when it is started again.
    #[test]
    fn starting_an_older_run_again_says_nothing_about_a_newer_commit() {
        use RunState::*;
        let superseded = |older, newer| {
            let again = Run {
                attempt: 2,
                at: at(9),
                ..run(1, older)
            };
            let newer = Run {
                at: at(5),
                ..run(2, newer)
            };
            let s = Snapshot {
                runs: vec![newer, again],
                ..snapshot()
            };
            let index = RunIndex::new(&s);
            [&s.runs[0], &s.runs[1]].map(|run| index.is_superseded(run))
        };

        for (older, newer) in [
            (Passed, Failed),
            // The newer commit still counts, whatever becomes of the older one.
            (Passed, Passed),
            (Running, Passed),
            (Running, Running),
        ] {
            assert!(!superseded(older, newer)[0], "{older:?} {newer:?}");
        }
        // Such as going back to an older version, which didn't work.
        assert!(!superseded(Failed, Passed)[1]);
        assert!(!superseded(WaitingForApproval, Passed)[1]);
    }
}
