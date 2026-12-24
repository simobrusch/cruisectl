//! Hands that change nothing but note what they were told to do.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::time::{Instant, sleep};

use crate::domain::{Deed, LogEntry, Made};
use crate::ports::{Found, GitHubHands, PortError, Sent};
use crate::store::{SavedDeed, Store};

type Answers<T> = Mutex<VecDeque<Result<T, PortError>>>;

pub struct Hands {
    database: PathBuf,
    /// How long GitHub takes for a deed.
    takes: Mutex<Duration>,
    /// Taken from the front. Without one, all goes well.
    made: Answers<Made>,
    /// Without one, nobody can tell.
    found: Answers<Found>,
    /// What went out, for whom and when.
    pub sent: Mutex<Vec<(String, Deed, Instant)>>,
    pub looks: Mutex<Vec<Instant>>,
    /// How long a look takes.
    pub looks_for: Mutex<Duration>,
    /// What each look was told about the deed.
    pub told: Mutex<Vec<Sent>>,
    /// What time it is for GitHub.
    pub clock: Mutex<Option<Timestamp>>,
    /// What the table of deeds had at the moment of each.
    pub known: Mutex<Vec<Vec<SavedDeed>>>,
    /// The saved log at the moment of each deed.
    pub logs: Mutex<Vec<Vec<LogEntry>>>,
}

impl Hands {
    pub fn new(database: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            database,
            takes: Mutex::default(),
            made: Mutex::default(),
            found: Mutex::default(),
            sent: Mutex::default(),
            looks: Mutex::default(),
            looks_for: Mutex::default(),
            told: Mutex::default(),
            clock: Mutex::new(Some(Timestamp::now())),
            known: Mutex::default(),
            logs: Mutex::default(),
        })
    }

    pub fn answer(&self, answer: Result<Made, PortError>) {
        self.made.lock().expect("lock").push_back(answer);
    }

    pub fn find(&self, answer: Result<Found, PortError>) {
        self.found.lock().expect("lock").push_back(answer);
    }

    pub fn take_seconds(&self, seconds: u64) {
        *self.takes.lock().expect("lock") = Duration::from_secs(seconds);
    }

    pub fn deeds(&self) -> Vec<Deed> {
        let sent = self.sent.lock().expect("lock");
        sent.iter().map(|(_, deed, _)| deed.clone()).collect()
    }

    pub fn look_count(&self) -> usize {
        self.looks.lock().expect("lock").len()
    }
}

#[async_trait]
impl GitHubHands for Hands {
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        let store = Store::open(&self.database).expect("open");
        let log = store.recent_log(100).expect("read the log").items;
        self.logs.lock().expect("lock").push(log);
        let known = store.deeds().expect("read the deeds").items;
        self.known.lock().expect("lock").push(known);
        let sent = (me.to_string(), deed.clone(), Instant::now());
        self.sent.lock().expect("lock").push(sent);
        let takes = *self.takes.lock().expect("lock");
        sleep(takes).await;
        let answer = self.made.lock().expect("lock").pop_front();
        answer.unwrap_or(Ok(Made::Done))
    }

    async fn find_out(&self, _: &str, _: &Deed, sent: &Sent) -> Result<Found, PortError> {
        self.told.lock().expect("lock").push(sent.clone());
        self.looks.lock().expect("lock").push(Instant::now());
        let takes = *self.looks_for.lock().expect("lock");
        sleep(takes).await;
        let answer = self.found.lock().expect("lock").pop_front();
        answer.unwrap_or(Ok(Found::Unclear))
    }

    async fn now(&self) -> Option<Timestamp> {
        *self.clock.lock().expect("lock")
    }
}
