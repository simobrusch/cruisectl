//! How old the data of each repo is. Its parts can come one after another, so one
//! answer alone seldom has all of them.

use std::collections::HashMap;

use jiff::Timestamp;

use crate::domain::Repo;
use crate::ports::{GitHubData, GitHubFetched, GitHubPart};

/// When GitHub last told about the parts of a repo, `None` if it never did.
#[derive(Clone, Copy, Debug)]
struct Parts {
    prs: Option<Timestamp>,
    runs: Option<Timestamp>,
}

/// By the ID of the repo.
#[derive(Debug, Default)]
pub struct Ages(HashMap<String, Parts>);

impl Ages {
    /// Takes note of an answer with data. `old` is what was known before it.
    pub fn take(&mut self, fetched: &GitHubFetched, new: &GitHubData, old: &[Repo]) {
        let lacks = |part: GitHubPart| fetched.missing.contains(&part);
        let ages = new.repos.iter().map(|repo| {
            let known = self.0.get(&repo.id).copied().unwrap_or_else(|| {
                // Before a restart, nobody noted more than the age of the whole.
                let old = old.iter().find(|old| old.id == repo.id);
                let at = old.and_then(|old| old.synced_at);
                Parts { prs: at, runs: at }
            });
            let age = |part, known| {
                if lacks(part) { known } else { repo.synced_at }
            };
            let parts = Parts {
                prs: age(GitHubPart::Prs(repo.id.clone()), known.prs),
                runs: age(GitHubPart::Runs(repo.id.clone()), known.runs),
            };
            (repo.id.clone(), parts)
        });
        self.0 = ages.collect();
    }

    /// Gives each repo the age of its oldest part.
    pub fn show(&self, repos: &mut [Repo]) {
        for repo in repos {
            if let Some(parts) = self.0.get(&repo.id) {
                repo.synced_at = parts.prs.zip(parts.runs).map(|(prs, runs)| prs.min(runs));
            }
        }
    }
}
