//! Asks the ports for new data.

use std::time::Duration;

use jiff::Timestamp;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};

use super::core::{CALL_LIMIT, Engine};
use super::pace::{By, Turns};
use super::state::State;
use super::text::{broken, no_answer};
use super::trouble::Source;
use crate::ports::PortError;

/// How long a whole fetch may take. It is many requests, and the services can
/// ask for a pause before each of them.
pub(super) const FETCH_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Where new data comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    Jira,
    GitHub,
    Agents,
}

impl Feed {
    fn source(self) -> Source {
        match self {
            Self::Jira => Source::Jira,
            Self::GitHub => Source::GitHub,
            Self::Agents => Source::Agents,
        }
    }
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
                | PortError::Login { .. },
            ) => Self::Silent,
            Err(_) => Self::Failed,
        }
    }
}

pub struct Sources {
    jira: Turns,
    github: Turns,
    agents: Turns,
}

impl Sources {
    pub fn new(min_pause: Duration) -> Self {
        let [jira, github, agents] = [min_pause; 3].map(Turns::new);
        Self {
            jira,
            github,
            agents,
        }
    }

    /// There is another account, which nobody has asked to wait.
    pub(super) fn forget_account(&self, feed: Feed) {
        self.turns(feed).forget_pauses();
    }

    pub(super) fn turns(&self, feed: Feed) -> &Turns {
        match feed {
            Feed::Jira => &self.jira,
            Feed::GitHub => &self.github,
            Feed::Agents => &self.agents,
        }
    }
}

/// Why a port gave no answer at all.
pub enum Lost {
    TooLate,
    Panicked,
}

/// Calls a port in a task of its own, so that a panic stays there. The task
/// ends with the time limit, or when the caller stops waiting.
pub async fn ask<T: Send + 'static>(
    limit: Duration,
    call: impl Future<Output = T> + Send + 'static,
) -> Result<T, Lost> {
    let mut task = JoinSet::new();
    task.spawn(call);
    match timeout(limit, task.join_next()).await {
        Ok(Some(Ok(answer))) => Ok(answer),
        Ok(_) => Err(Lost::Panicked),
        Err(_) => Err(Lost::TooLate),
    }
}

/// Asks for data. No answer is a problem like any other.
pub(super) async fn fetch<T: Send + 'static>(
    limit: Duration,
    service: &str,
    call: impl Future<Output = Result<T, PortError>> + Send + 'static,
) -> Result<T, PortError> {
    ask(limit, call).await.unwrap_or_else(|lost| {
        Err(PortError::NoAnswer(match lost {
            Lost::TooLate => no_answer(service),
            Lost::Panicked => broken(service),
        }))
    })
}

impl Engine {
    /// Fetches everything that may be fetched now. Each source shows its data as
    /// soon as it answers, and a failing one only adds a problem.
    pub async fn sync(&self) {
        tokio::join!(
            self.sync_feed(Feed::Jira, By::Engine),
            self.sync_feed(Feed::GitHub, By::Engine),
            self.sync_feed(Feed::Agents, By::Engine),
        );
    }

    pub(super) async fn sync_feed(&self, feed: Feed, by: By) {
        match feed {
            Feed::Jira => {
                self.sync_jira(by).await;
                self.settle_finished().await;
            }
            Feed::GitHub => self.sync_github(by).await,
            Feed::Agents => self.sync_agents(by).await,
        }
    }

    /// Returns once the source may be asked again. Then its pause is over for
    /// clients too.
    pub(super) async fn wait_for(&self, feed: Feed) {
        self.sources().turns(feed).wait().await;
        let mut state = self.lock();
        if !state.stop.is_on && state.trouble.end_pause(feed.source()) {
            self.publish(&mut state);
        }
    }

    /// There is a new login, so what became of the old one means nothing.
    pub(super) fn forget_rejection(&self, feed: Feed) {
        self.sources().turns(feed).forget_rejection();
        let mut state = self.lock();
        if !state.stop.is_on && state.trouble.end_rejection(feed.source()) {
            self.publish(&mut state);
        }
    }

    /// Ends every pause on time and never returns. The check of a change can
    /// begin a new one at any time.
    pub(super) async fn end_pauses(&self, feed: Feed) {
        loop {
            self.wait_for(feed).await;
            self.sources().turns(feed).busy_again().await;
        }
    }

    /// Whether the user still waits for the fetch that they asked for.
    pub(super) fn owes(&self, feed: Feed, asked: Instant) -> bool {
        !self.is_stopped() && self.sources().turns(feed).owes(asked)
    }

    /// Returns how the first fetch ended.
    async fn sync_jira(&self, by: By) -> Round {
        let jira = &self.sources().jira;
        let round = async {
            self.lock().begin_round();
            let first = self.fetch_jira().await;
            // Without an answer, the next sync is soon enough.
            if first == Round::Worked && self.lock().has_doubts() {
                // A change that begins during the pause can add doubts.
                jira.rest().await;
                if self.lock().ask_again() {
                    self.fetch_jira().await;
                }
            }
            Some(first)
        };
        jira.take(by, round).await
    }

    /// Asks Jira what became of a change, and returns how that ended. The user
    /// waits for this, so a long fetch goes on without the change.
    pub(super) async fn check_jira(&self) -> Round {
        let engine = self.clone();
        let check = tokio::spawn(async move { engine.sync_jira(By::Engine).await });
        match timeout(CALL_LIMIT, check).await {
            Ok(round) => round.unwrap_or_default(),
            Err(_) => Round::Silent,
        }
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
        self.sources().jira.take(By::Engine, check).await;
    }

    async fn fetch_jira(&self) -> Round {
        if self.is_stopped() {
            return Round::Failed;
        }
        let (jira, login, ask) = {
            let mut state = self.lock();
            let jira = self.jira_now(&mut state);
            state.begin_fetch();
            (jira, *self.logins().borrow(), state.next_ask())
        };
        let call = fetch(FETCH_LIMIT, "Jira", async move { jira.fetch(&ask).await });
        let answer = tokio::select! {
            // First, so that an answer for the old login never sets the pace of
            // the new one, even if both come at once.
            biased;
            () = self.until_other_login(login) => return Round::Failed,
            answer = self.sources().jira.follow(call) => answer,
        };
        let round = Round::of(&answer);
        if self.take_jira(login, answer) {
            if round == Round::Worked {
                self.seek_again();
                self.seek_edits();
                self.seek_posts();
            }
            round
        } else {
            Round::Failed
        }
    }

    async fn sync_github(&self, by: By) {
        let turns = &self.sources().github;
        let fetch = async {
            if self.is_stopped() {
                return None;
            }
            let github = self.ports().github.clone();
            let (login, ask, doubtful) = {
                let mut state = self.lock();
                (
                    *self.github_logins().borrow(),
                    state.github.next_ask(Timestamp::now()),
                    // Only an answer to a later question proves something about them.
                    state.known.doubtful_turns(),
                )
            };
            let asked = ask.clone();
            let call = fetch(
                FETCH_LIMIT,
                "GitHub",
                async move { github.fetch(&asked).await },
            );
            let answer = tokio::select! {
                // First, for the same reason as with Jira.
                biased;
                () = self.until_other_github_login(login) => return Some(Round::Failed),
                answer = turns.follow(call) => answer,
            };
            let round = Round::of(&answer);
            self.take_in(|state| {
                if *self.github_logins().borrow() == login {
                    state.take_github(&ask, answer, &doubtful);
                }
            });
            if round == Round::Worked {
                let engine = self.clone();
                tokio::spawn(async move { engine.look_for_taken().await });
            }
            Some(round)
        };
        turns.take(by, fetch).await;
    }

    async fn sync_agents(&self, by: By) {
        let turns = &self.sources().agents;
        let fetch = async {
            if self.is_stopped() {
                return None;
            }
            let agents = self.ports().agents.clone();
            let call = fetch(
                FETCH_LIMIT,
                "The agents",
                async move { agents.sessions().await },
            );
            let answer = turns.follow(call).await;
            let round = Round::of(&answer);
            self.take_in(|state| state.take_sessions(answer));
            Some(round)
        };
        turns.take(by, fetch).await;
    }

    /// Takes the answer of a fetch.
    fn take_in(&self, take: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        if state.stop.is_on {
            return;
        }
        take(&mut state);
        self.publish_news(&mut state);
    }

    /// If nothing changed but the ages of the data, clients only hear of them.
    pub(super) fn publish_news(&self, state: &mut State) {
        let snapshot = state.snapshot();
        let is_known = snapshot.shows_the_same(&self.updates().borrow());
        if is_known {
            self.publish_ages(snapshot.ages());
        } else {
            self.publish(state);
        }
    }
}
