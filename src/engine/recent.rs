//! The stories that we changed a moment ago. Jira's lists can lag behind, so a
//! fetch has to look at these more closely.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::Instant;

use crate::domain::IssueId;

const LAG: Duration = Duration::from_secs(2 * 60);

#[derive(Default)]
pub struct Recent(BTreeMap<IssueId, Instant>);

impl Recent {
    /// Call this when a change is sent and again when Jira has answered: also
    /// a change without an answer may have been made.
    pub fn note(&mut self, ids: impl IntoIterator<Item = IssueId>) {
        let now = Instant::now();
        self.0.extend(ids.into_iter().map(|id| (id, now)));
    }

    pub fn ids(&mut self) -> Vec<IssueId> {
        self.0.retain(|_, at| at.elapsed() < LAG);
        self.0.keys().cloned().collect()
    }
}
