//! For which environments a yes is enough, as the settings say right now. An approval
//! can't be undone, so nothing that was read earlier counts.

use std::sync::Arc;
use std::time::Duration;

use tokio::task::spawn_blocking;

use crate::domain::{Deed, Snapshot};
use crate::engine::Engine;
use crate::engine::blocking::within;

/// How long the settings may take. After that, the name has to be typed.
const LIMIT: Duration = Duration::from_secs(3);

/// What was read for one approval. For all other deeds, there is nothing to read.
pub struct Quick(Option<(String, Vec<String>)>);

impl Quick {
    /// The snapshot with this instead of what it says itself.
    pub fn within(&self, mut snapshot: Arc<Snapshot>) -> Arc<Snapshot> {
        if let Some((id, environments)) = &self.0 {
            let repos = &mut Arc::make_mut(&mut snapshot).repos;
            for repo in repos.iter_mut().filter(|repo| repo.id == *id) {
                repo.quick_environments.clone_from(environments);
            }
        }
        snapshot
    }
}

impl Engine {
    /// This can wait for the disk, so nobody may hold the state meanwhile.
    pub(super) async fn quick_environments(&self, deed: &Deed) -> Quick {
        let Deed::Deploy {
            repo,
            approve: true,
            ..
        } = deed
        else {
            return Quick(None);
        };
        let (github, id) = (self.ports().github.clone(), repo.clone());
        let read = move || within(LIMIT, move || github.quick_environments(&id));
        let read = spawn_blocking(read).await;
        let environments = read.ok().and_then(Result::ok).unwrap_or_default();
        Quick(Some((repo.clone(), environments)))
    }
}
