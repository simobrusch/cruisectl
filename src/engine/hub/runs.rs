//! What an answer leaves open about its runs: jobs that were not read this time,
//! and the pull request that a run is about.

use std::collections::HashMap;

use crate::domain::{Pr, Run};

/// The runs with what older answers told about them. Jobs only count for the same
/// attempt in the same state: those of a run that has ended since would still run.
pub fn with_known_jobs(runs: Vec<Run>, old: &[Run]) -> Vec<Run> {
    let old: HashMap<u64, &Run> = old.iter().map(|run| (run.id, run)).collect();
    let with_known = |run: Run| {
        let known = old.get(&run.id).filter(|old| old.repo == run.repo);
        let is_same = |old: &&&Run| old.attempt == run.attempt && old.state == run.state;
        let jobs = known.filter(is_same).and_then(|old| old.jobs.clone());
        Run {
            // A newer commit of the pull request changes nothing about that.
            pr: run.pr.or_else(|| known.and_then(|old| old.pr.clone())),
            jobs: run.jobs.or(jobs),
            ..run
        }
    };
    runs.into_iter().map(with_known).collect()
}

/// Finds the pull request of each run by its branch and commit. A branch of a fork
/// has its owner before its name, so it is never taken for one of the repo.
pub fn link(runs: &mut [Run], prs: &[Pr]) {
    let mut by_head: HashMap<_, Vec<&Pr>> = HashMap::new();
    for pr in prs {
        let head = (&pr.id.repo, &pr.branch, &pr.head);
        by_head.entry(head).or_default().push(pr);
    }
    for run in runs {
        let found = by_head.get(&(&run.repo, &run.branch, &run.head));
        if let Some(pr) = found.and_then(|prs| clear_one(prs)) {
            run.pr = Some(pr.id.clone());
        }
    }
}

/// The only one, or the only open one.
fn clear_one<'a>(prs: &[&'a Pr]) -> Option<&'a Pr> {
    let open: Vec<&Pr> = prs.iter().copied().filter(|pr| pr.is_open()).collect();
    let candidates = if open.is_empty() { prs } else { &open };
    match candidates {
        [pr] => Some(pr),
        _ => None,
    }
}
