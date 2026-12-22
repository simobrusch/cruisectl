//! Which runs belong to a pull request, and which of them still count.

use std::collections::HashMap;

use jiff::Timestamp;

use super::{Pr, PrId, Run, RunState, Snapshot};

/// Repo, workflow and branch.
type Workflow<'a> = (&'a str, &'a str, &'a str);
/// Of two runs, the later one is newer. With the same time, the ID decides.
type Age = (Timestamp, u64);

/// The newest runs of a workflow on a branch.
struct Newest {
    of_all: Age,
    /// Only those that passed or failed.
    finished: Option<Age>,
}

/// The runs of a snapshot, prepared for many questions about them.
pub struct RunIndex<'a> {
    by_pr: HashMap<&'a PrId, Vec<&'a Run>>,
    /// Runs that name no pull request, by repo and then by branch.
    by_branch: HashMap<&'a str, HashMap<&'a str, Vec<&'a Run>>>,
    newest: HashMap<Workflow<'a>, Newest>,
}

impl<'a> RunIndex<'a> {
    pub fn new(s: &'a Snapshot) -> Self {
        let mut index = Self {
            by_pr: HashMap::new(),
            by_branch: HashMap::new(),
            newest: HashMap::new(),
        };
        for run in &s.runs {
            match &run.pr {
                Some(id) => index.by_pr.entry(id).or_default().push(run),
                None => {
                    let branches = index.by_branch.entry(&run.repo).or_default();
                    branches.entry(&run.branch).or_default().push(run);
                }
            }
            let is_finished = matches!(run.state, RunState::Passed | RunState::Failed);
            let newest = index.newest.entry(workflow(run)).or_insert(Newest {
                of_all: age(run),
                finished: None,
            });
            newest.of_all = newest.of_all.max(age(run));
            newest.finished = newest.finished.max(is_finished.then(|| age(run)));
        }
        index
    }

    /// The runs of a pull request, replaced ones included. A run belongs to the
    /// pull request that it names, or else to the one with its branch.
    pub fn runs_of(&self, pr: &Pr) -> impl Iterator<Item = &'a Run> {
        let named = self.by_pr.get(&pr.id);
        let branches = self.by_branch.get(pr.id.repo.as_str());
        let others = branches.and_then(|branches| branches.get(pr.branch.as_str()));
        named.into_iter().chain(others).flatten().copied()
    }

    /// Whether a newer run of the same workflow on the same branch replaces this
    /// one. A failure is only replaced by a newer pass or failure, so it counts
    /// until the workflow has come to an end again.
    pub fn is_superseded(&self, run: &Run) -> bool {
        self.newest.get(&workflow(run)).is_some_and(|newest| {
            if run.state == RunState::Failed {
                newest.finished > Some(age(run))
            } else {
                newest.of_all > age(run)
            }
        })
    }

    /// Whether every run that counts has passed. That is also true without any.
    pub fn has_passed(&self, pr: &Pr) -> bool {
        let mut current = self.runs_of(pr).filter(|run| !self.is_superseded(run));
        current.all(|run| run.state == RunState::Passed)
    }
}

fn workflow(run: &Run) -> Workflow<'_> {
    (&run.repo, &run.workflow, &run.branch)
}

fn age(run: &Run) -> Age {
    (run.at, run.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fixtures::*;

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

    #[test]
    fn only_a_newer_end_replaces_a_failure() {
        use RunState::*;
        for (old, new, replaced) in [
            (Failed, Running, false),
            (Failed, Cancelled, false),
            (Failed, Passed, true),
            (Failed, Failed, true),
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
}
