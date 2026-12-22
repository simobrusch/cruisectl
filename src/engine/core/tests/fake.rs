//! The demo ports with delays and errors that a test chooses.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::time::sleep;

use crate::demo;
use crate::domain::{Session, StoryKey};
use crate::ports::{Agents, GitHub, GitHubData, Jira, JiraData, PortError, Ports};

/// How a port answers. The default answers correctly and at once.
#[derive(Clone, Default)]
pub struct Reply {
    /// How long Jira takes until it reads or changes its data.
    pub wait: Duration,
    /// How long its answer takes after that.
    pub delay: Duration,
    pub error: Option<PortError>,
    pub panics: bool,
    /// How many stories of the change Jira takes in spite of the error.
    pub takes: usize,
}

pub fn after(seconds: u64) -> Reply {
    Reply {
        delay: Duration::from_secs(seconds),
        ..Reply::default()
    }
}

/// Jira reads or changes its data only at the end.
pub fn reading_after(seconds: u64) -> Reply {
    Reply {
        wait: Duration::from_secs(seconds),
        ..Reply::default()
    }
}

pub fn failing(error: PortError) -> Reply {
    Reply {
        error: Some(error),
        ..Reply::default()
    }
}

pub fn panicking() -> Reply {
    Reply {
        panics: true,
        ..Reply::default()
    }
}

pub type Answer = Option<Result<(), PortError>>;

pub struct Fake {
    /// The real services, which other people can change as well.
    pub world: Ports,
    calls: Mutex<Vec<String>>,
    /// Every change that Jira got, and its answer once it is on its way back.
    got: Mutex<Vec<(String, Answer)>>,
    changes: Mutex<Reply>,
    fetches: Mutex<Reply>,
    github: Mutex<Reply>,
    agents: Mutex<Reply>,
    /// How often Jira's data was read, and the last read that was answered.
    reads: AtomicUsize,
    answered: AtomicUsize,
}

impl Fake {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            world: demo::ports(Timestamp::UNIX_EPOCH),
            calls: Mutex::default(),
            got: Mutex::default(),
            changes: Mutex::default(),
            fetches: Mutex::default(),
            github: Mutex::default(),
            agents: Mutex::default(),
            reads: AtomicUsize::default(),
            answered: AtomicUsize::default(),
        })
    }

    pub fn ports(self: &Arc<Self>) -> Ports {
        Ports {
            jira: self.clone(),
            github: self.clone(),
            agents: self.clone(),
        }
    }

    pub fn on_change(&self, reply: Reply) {
        *self.changes.lock().expect("lock") = reply;
    }

    pub fn on_fetch(&self, reply: Reply) {
        *self.fetches.lock().expect("lock") = reply;
    }

    pub fn on_github(&self, reply: Reply) {
        *self.github.lock().expect("lock") = reply;
    }

    pub fn on_agents(&self, reply: Reply) {
        *self.agents.lock().expect("lock") = reply;
    }

    /// All calls to Jira so far.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("lock").clone()
    }

    /// The calls to Jira that change something.
    pub fn changes(&self) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|call| call != "fetch");
        calls
    }

    /// The changes that Jira got, with its answers so far.
    pub fn got(&self) -> Vec<(String, Answer)> {
        self.got.lock().expect("lock").clone()
    }

    pub fn got_count(&self) -> usize {
        self.got.lock().expect("lock").len()
    }

    /// The number of the last read of Jira's data.
    pub fn last_read(&self) -> usize {
        self.reads.load(SeqCst)
    }

    /// The number of the last read that the engine got.
    pub fn last_answered(&self) -> usize {
        self.answered.load(SeqCst)
    }

    fn note(&self, call: String) {
        self.calls.lock().expect("lock").push(call);
    }

    /// Notes the call and later its answer.
    async fn answered(
        &self,
        call: String,
        change: impl Future<Output = Result<(), PortError>>,
    ) -> Result<(), PortError> {
        self.note(call.clone());
        let at = {
            let mut got = self.got.lock().expect("lock");
            got.push((call, None));
            got.len() - 1
        };
        let answer = change.await;
        self.got.lock().expect("lock")[at].1 = Some(answer.clone());
        answer
    }

    /// Waits until Jira changes its data.
    async fn begin(&self) -> Reply {
        let reply = self.changes.lock().expect("lock").clone();
        sleep(reply.wait).await;
        reply
    }
}

impl Reply {
    /// Whether Jira makes a change of a single story. Only after an unknown
    /// error, it may have made it nevertheless.
    fn takes_all(&self) -> bool {
        match self.error {
            None => !self.panics,
            Some(PortError::Other(_)) => self.takes > 0,
            Some(_) => false,
        }
    }

    async fn end(self) -> Result<(), PortError> {
        sleep(self.delay).await;
        assert!(!self.panics, "the port panics on purpose");
        self.error.map_or(Ok(()), Err)
    }
}

/// Answers late with the data from when it was asked.
async fn answer<T>(reply: &Mutex<Reply>, data: T) -> Result<T, PortError> {
    let reply = reply.lock().expect("lock").clone();
    assert!(!reply.panics, "the port panics on purpose");
    sleep(reply.delay).await;
    reply.error.map_or(Ok(data), Err)
}

#[async_trait]
impl Jira for Fake {
    async fn fetch(&self) -> Result<JiraData, PortError> {
        self.note("fetch".into());
        let wait = self.fetches.lock().expect("lock").wait;
        sleep(wait).await;
        let data = self.world.jira.fetch().await?;
        let read = self.reads.fetch_add(1, SeqCst) + 1;
        let data = answer(&self.fetches, data).await?;
        self.answered.store(read, SeqCst);
        Ok(data)
    }

    async fn move_story(&self, key: &StoryKey, from: &str, to: &str) -> Result<(), PortError> {
        let change = async {
            let reply = self.begin().await;
            if reply.takes_all() {
                self.world.jira.move_story(key, from, to).await?;
            }
            reply.end().await
        };
        let call = format!("move {key}: {from} > {to}");
        self.answered(call, change).await
    }

    async fn rank(&self, key: &StoryKey, before: Option<&StoryKey>) -> Result<(), PortError> {
        let place = before.map_or("the end".into(), StoryKey::to_string);
        let change = async {
            let reply = self.begin().await;
            if reply.takes_all() {
                self.world.jira.rank(key, before).await?;
            }
            reply.end().await
        };
        self.answered(format!("rank {key}: {place}"), change).await
    }

    async fn set_sprint(&self, keys: &[StoryKey], sprint: Option<u64>) -> Result<(), PortError> {
        let names: Vec<_> = keys.iter().map(StoryKey::to_string).collect();
        let change = async {
            let reply = self.begin().await;
            let count = if reply.error.is_some() {
                reply.takes
            } else {
                keys.len()
            };
            let taken = &keys[..count.min(keys.len())];
            self.world.jira.set_sprint(taken, sprint).await?;
            reply.end().await
        };
        let call = format!("sprint {}: {sprint:?}", names.join(" "));
        self.answered(call, change).await
    }
}

#[async_trait]
impl GitHub for Fake {
    async fn fetch(&self) -> Result<GitHubData, PortError> {
        let data = self.world.github.fetch().await?;
        answer(&self.github, data).await
    }
}

#[async_trait]
impl Agents for Fake {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        let sessions = self.world.agents.sessions().await?;
        answer(&self.agents, sessions).await
    }
}
