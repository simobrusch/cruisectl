//! Undos of which Jira refuses some stories.

use super::*;

/// An undo that was sent. If Jira refuses some of its stories, the others go
/// next to other neighbors.
pub struct Undone {
    id: u64,
    moved: Vec<String>,
    before: Vec<Story>,
    refused: usize,
}

impl Undone {
    pub fn by(t: &Setup, id: u64, before: &[Story]) -> Option<Self> {
        let state = t.engine.lock();
        let change = state.changes.iter().find(|change| change.id == id)?;
        Some(Self {
            id: change.undoes?,
            moved: change.keys.iter().map(|key| key.0.clone()).collect(),
            before: before.to_vec(),
            refused: 0,
        })
    }
}

impl Watcher {
    pub fn allow_other_neighbors(&mut self, t: &Setup) {
        let got = self.got(t);
        for running in &mut self.running {
            let Some(undone) = &mut running.undone else {
                continue;
            };
            let facts = Facts::new(&running.plan, &got[running.calls_before..]);
            if facts.refused.len() == undone.refused {
                continue;
            }
            undone.refused = facts.refused.len();
            let mut left = undone.moved.clone();
            left.retain(|name| !facts.refused.contains(&name.as_str()));
            let reverse = self.changes[&undone.id].reverse(&left, &undone.before);
            self.tries.allow(&reverse.calls, t.fake.got_count());
            for call in reverse.calls {
                *self.allowed.entry(call).or_default() += 1;
            }
        }
    }
}
