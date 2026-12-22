//! Asks the ports for new data.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::core::{Engine, PORT_TIMEOUT};
use super::text::{broken, no_answer};
use crate::ports::PortError;

/// Lets one fetch of a source run at a time, so that older data never replaces
/// newer data. Callers that wait share the next fetch.
#[derive(Default)]
pub struct Turns {
    started: AtomicU64,
    last: Mutex<Finished>,
}

/// How a fetch ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Round {
    Worked,
    /// Also if nothing was asked.
    #[default]
    Failed,
    /// There was no answer, or the service lets nobody in: the next call would
    /// fail as well.
    Silent,
}

impl Round {
    fn of<T>(answer: &Result<T, PortError>) -> Self {
        match answer {
            Ok(_) => Self::Worked,
            Err(
                PortError::NoAnswer(_)
                | PortError::Offline
                | PortError::Busy { .. }
                | PortError::Login(_),
            ) => Self::Silent,
            Err(_) => Self::Failed,
        }
    }
}

/// The number of the last finished fetch, and how it ended.
#[derive(Default)]
struct Finished {
    number: u64,
    round: Round,
}

impl Turns {
    /// Returns once a fetch that began after this call has finished.
    /// `fetch` returns how it ended, or `None` if there was nothing to do.
    async fn take(&self, fetch: impl Future<Output = Option<Round>>) -> Round {
        let seen = self.started.load(Ordering::SeqCst);
        let mut last = self.last.lock().await;
        if last.number > seen {
            return last.round;
        }
        // Only the holder of the lock counts up.
        let number = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(round) = fetch.await {
            *last = Finished { number, round };
        }
        last.round
    }
}

#[derive(Default)]
pub struct Sources {
    jira: Turns,
    github: Turns,
    agents: Turns,
}

/// Why a port gave no answer at all.
pub enum Lost {
    TooLate,
    Panicked,
}

/// Calls a port in a task of its own, so that a panic stays there. The task
/// ends with the time limit, or when the caller stops waiting.
pub async fn ask<T: Send + 'static>(
    call: impl Future<Output = T> + Send + 'static,
) -> Result<T, Lost> {
    let mut task = JoinSet::new();
    task.spawn(call);
    match timeout(PORT_TIMEOUT, task.join_next()).await {
        Ok(Some(Ok(answer))) => Ok(answer),
        Ok(_) => Err(Lost::Panicked),
        Err(_) => Err(Lost::TooLate),
    }
}

/// Asks for new data. No answer is a problem like any other.
async fn fetch<T: Send + 'static>(
    service: &str,
    call: impl Future<Output = Result<T, PortError>> + Send + 'static,
) -> Result<T, PortError> {
    ask(call).await.unwrap_or_else(|lost| {
        Err(PortError::NoAnswer(match lost {
            Lost::TooLate => no_answer(service),
            Lost::Panicked => broken(service),
        }))
    })
}

impl Engine {
    /// Fetches everything. Each source shows its data as soon as it answers,
    /// and a failing one only adds a problem.
    pub async fn sync(&self) {
        tokio::join!(self.sync_jira(), self.sync_github(), self.sync_agents());
    }

    /// Returns how the first fetch ended.
    pub(super) async fn sync_jira(&self) -> Round {
        let round = async {
            self.lock().begin_round();
            let first = self.fetch_jira().await;
            // Without an answer, the next sync is soon enough.
            if first == Round::Worked && self.lock().ask_again() {
                self.fetch_jira().await;
            }
            Some(first)
        };
        self.sources().jira.take(round).await
    }

    /// Asks Jira for an order that is in doubt, unless this round already did.
    pub(super) async fn check_orders(&self) {
        let check = async {
            let ask = self.lock().ask_again();
            if ask {
                Some(self.fetch_jira().await)
            } else {
                None
            }
        };
        self.sources().jira.take(check).await;
    }

    async fn fetch_jira(&self) -> Round {
        if self.is_stopped() {
            return Round::Failed;
        }
        let ask = {
            let mut state = self.lock();
            state.begin_fetch();
            state.next_ask()
        };
        let jira = self.ports().jira.clone();
        let answer = fetch("Jira", async move { jira.fetch(&ask).await }).await;
        let round = Round::of(&answer);
        self.change(|state| state.take_jira(answer));
        round
    }

    async fn sync_github(&self) {
        let fetch = async {
            if self.is_stopped() {
                return None;
            }
            let github = self.ports().github.clone();
            let answer = fetch("GitHub", async move { github.fetch().await }).await;
            let round = Round::of(&answer);
            self.change(|state| state.take_github(answer));
            Some(round)
        };
        self.sources().github.take(fetch).await;
    }

    async fn sync_agents(&self) {
        let fetch = async {
            if self.is_stopped() {
                return None;
            }
            let agents = self.ports().agents.clone();
            let answer = fetch("The agents", async move { agents.sessions().await }).await;
            let round = Round::of(&answer);
            self.change(|state| state.take_sessions(answer));
            Some(round)
        };
        self.sources().agents.take(fetch).await;
    }
}
