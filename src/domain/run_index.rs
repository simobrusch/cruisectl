//! Which runs belong to a pull request, and which of them still count.

use std::collections::HashMap;

use jiff::Timestamp;

use super::{Pr, PrId, Run, RunState, Snapshot};

/// Repo, series and branch.
type Series<'a> = (&'a str, &'a str, &'a str);
/// When a run started, its ID, and whether it passed or failed.
type Sibling = (Timestamp, u64, bool);

/// The runs of a snapshot, prepared for many questions about them.
pub struct RunIndex<'a> {
    by_pr: HashMap<&'a PrId, Vec<&'a Run>>,
    /// Runs that name no pull request, by repo and then by branch.
    by_branch: HashMap<&'a str, HashMap<&'a str, Vec<&'a Run>>>,
    siblings: HashMap<Series<'a>, Vec<Sibling>>,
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
            let is_finished = run.state == RunState::Passed || run.state.has_failed();
            let siblings = index.siblings.entry(series(run)).or_default();
            siblings.push((run.at, run.id, is_finished));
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
        siblings.into_iter().flatten().any(|(at, id, is_finished)| {
            let is_newer = *at >= run.at && *id > run.id;
            is_newer && (*is_finished || !run.state.has_failed())
        })
    }
}

fn series(run: &Run) -> Series<'_> {
    (&run.repo, &run.series, &run.branch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures::*;
    use crate::domain::{PrState, Sha};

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
