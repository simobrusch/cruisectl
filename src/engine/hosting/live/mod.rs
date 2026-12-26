//! Agents in terminals: the user hands them a story, and works with them.
//!
//! The user sees everything that an agent is told before it starts. Meanwhile, the
//! engine watches its login and its folder, and in the end it takes over the commits.

mod demo;
mod follow;
mod left;
mod offer;
mod start;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio_util::task::TaskTracker;

use super::Host;
use super::folders::LiveFolders;
use crate::agent::live::LiveAgents;
use crate::clean::clean;
use crate::domain::{AgentAnswer, AgentRequest, JiraAccount};
use crate::engine::Engine;
use crate::terminal::{Colors, Size};

/// Between two looks at a folder in which an agent works.
const PAUSE: Duration = Duration::from_secs(5);
/// The place of all work folders, in the data folder.
const WORK: &str = "work";

const NO_AGENTS: &str = "Agents can't start here. Please report this.";

/// What agents in terminals need.
pub(super) struct Live {
    folders: Arc<dyn LiveFolders>,
    agents: Arc<dyn LiveAgents>,
    /// The work folders that somebody has right now.
    taken: Taken,
    /// Those that start, run or are looked after.
    tasks: TaskTracker,
    pause: Duration,
    /// Where all work folders are.
    root: PathBuf,
}

impl Live {
    pub fn new(folders: Arc<dyn LiveFolders>, agents: Arc<dyn LiveAgents>, data: &Path) -> Self {
        // Without links, as the folders of shells.
        let data = data.canonicalize().unwrap_or_else(|_| data.into());
        Self {
            folders,
            agents,
            taken: Taken::default(),
            tasks: TaskTracker::new(),
            pause: PAUSE,
            root: data.join(WORK),
        }
    }

    /// Nobody else gets this branch as long as somebody has this. `None` if somebody has it.
    pub fn claim(&self, repo: &str, branch: &str) -> Option<Claim> {
        self.taken.claim(repo, branch)
    }
}

/// Why an agent can't have this branch now.
pub(super) fn is_taken(branch: &str) -> String {
    format!(
        "Another agent still works on the branch {}, or its work is being put away. Look at \
         :agents, or try again in a moment.",
        clean(branch)
    )
}

/// The repo in lowercase, and the branch.
type Place = (String, String);

#[derive(Clone, Default)]
struct Taken(Arc<Mutex<HashSet<Place>>>);

/// Nobody else gets this work folder while somebody has this.
pub(super) struct Claim {
    taken: Taken,
    place: Place,
}

impl Taken {
    /// `None` if somebody has it already.
    fn claim(&self, repo: &str, branch: &str) -> Option<Claim> {
        let place = (repo.to_ascii_lowercase(), branch.to_string());
        self.lock().insert(place.clone()).then(|| Claim {
            taken: self.clone(),
            place,
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashSet<Place>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.taken.lock().remove(&self.place);
    }
}

impl Engine {
    /// Something about an agent in a terminal. It goes on even if nobody waits for the
    /// answer.
    pub async fn agent(
        &self,
        account: Option<JiraAccount>,
        request: AgentRequest,
        screen: (Size, Colors),
    ) -> AgentAnswer {
        let host = self.host();
        let answer = match host.as_deref().map(|host| (host, &host.live)) {
            Some((host, Some(live))) => match request {
                AgentRequest::Look(story) => {
                    let offer = self.offer(host, live, account.as_ref(), &story).await;
                    offer.map(|offer| AgentAnswer::Offer(Box::new(offer.shown)))
                }
                AgentRequest::Start(start) => {
                    let starting = self.start_live(host, live, account.as_ref(), *start, screen);
                    // It has many steps, so it's large.
                    Box::pin(starting).await
                }
            },
            _ if self.lock().demo => {
                let made_up = self.agent_of_demo(account.as_ref(), request, screen);
                made_up.await
            }
            _ => Err(NO_AGENTS.into()),
        };
        answer.unwrap_or_else(AgentAnswer::Failed)
    }

    /// Where all work folders are, if there can be any.
    pub(in crate::engine) fn work_root(&self) -> Option<PathBuf> {
        let host = self.host()?;
        host.live.as_ref().map(|live| live.root.clone())
    }
}

impl Host {
    /// Waits until the agents that have just ended are looked after.
    pub(super) async fn close_live(&self) {
        if let Some(live) = &self.live {
            live.tasks.close();
            live.tasks.wait().await;
        }
    }
}

#[cfg(test)]
mod tests;
