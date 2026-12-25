//! Room for the connections of all steps. Each connection takes two open files of the
//! engine, and one step may use up neither those nor the places of the others.

use std::sync::{Arc, LazyLock};

use rustix::process::{Resource, getrlimit};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How many connections each step can have whatever the others do.
const OWN: usize = 16;
/// How many more it can have, as long as there are shared places. All others have to
/// wait until one of these has ended.
const MORE: usize = 48;
/// How many places all steps share, if the system allows many open files.
const MOST_SHARED: usize = 1024;

/// For all steps of this process.
pub(super) fn shared() -> Arc<Semaphore> {
    static ALL: LazyLock<Arc<Semaphore>> =
        LazyLock::new(|| Arc::new(Semaphore::new(most_shared())));
    Arc::clone(&ALL)
}

/// Each connection takes two open files of the engine, so these take a quarter. The
/// rest is for the own places of each step, and for all else, such as the database.
pub(super) fn most_shared() -> usize {
    let limit = getrlimit(Resource::Nofile).current;
    let limit = limit.and_then(|limit| usize::try_from(limit).ok());
    limit.map_or(MOST_SHARED, |limit| (limit / 8).clamp(1, MOST_SHARED))
}

/// Where the connections of one step find room.
#[derive(Clone)]
pub(super) struct Places {
    own: Arc<Semaphore>,
    more: Arc<Semaphore>,
    shared: Arc<Semaphore>,
}

/// Its end makes room for another one.
pub(super) type Place = (OwnedSemaphorePermit, Option<OwnedSemaphorePermit>);

impl Places {
    pub fn new(shared: &Arc<Semaphore>) -> Self {
        Self {
            own: Arc::new(Semaphore::new(OWN)),
            more: Arc::new(Semaphore::new(MORE)),
            shared: Arc::clone(shared),
        }
    }

    /// Waits for a free one, first of all for an own one.
    pub async fn next(&self) -> Option<Place> {
        let shared = async {
            let more = Arc::clone(&self.more).acquire_owned().await.ok()?;
            let shared = Arc::clone(&self.shared).acquire_owned().await.ok()?;
            Some((more, Some(shared)))
        };
        tokio::select! {
            biased;
            own = Arc::clone(&self.own).acquire_owned() => own.ok().map(|own| (own, None)),
            place = shared => place,
        }
    }
}
