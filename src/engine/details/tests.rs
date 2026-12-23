use std::future::pending;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use tempfile::TempDir;
use tokio::time::Instant;

use super::*;
use crate::demo;
use crate::domain::Status;
use crate::domain::samples::{details, key};
use crate::ports::{
    Ask, Fetched, Jira, PortError, Ports, RankMove, Refusal, SprintMove, StatusMove, Unplanned,
};
use crate::store::Store;

#[derive(Clone)]
enum Answer {
    Works,
    Fails(PortError),
    Never,
    Panics,
}

/// Can do nothing but tell about a story.
struct Teller(Answer);

fn refuse<T, E: From<PortError>>() -> Result<T, E> {
    Err(PortError::Offline.into())
}

#[async_trait]
impl Jira for Teller {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        refuse()
    }

    async fn details(
        &self,
        asked: &StoryKey,
        known: Option<u64>,
    ) -> Result<StoryDetails, PortError> {
        assert_eq!(known, Some(4));
        assert_eq!(*asked, key());
        match self.0.clone() {
            Answer::Works => Ok(details()),
            Answer::Fails(error) => Err(error),
            Answer::Never => pending().await,
            Answer::Panics => panic!("the port panics on purpose"),
        }
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        refuse()
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        refuse()
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        refuse()
    }
}

fn engine(answer: Answer) -> (Engine, TempDir) {
    let folder = tempfile::tempdir().expect("temp dir");
    let store = Store::open(&folder.path().join("test.db")).expect("store");
    let ports = Ports {
        jira: Arc::new(Teller(answer)),
        ..demo::ports(Timestamp::UNIX_EPOCH)
    };
    (Engine::new(ports, store, true), folder)
}

#[tokio::test(start_paused = true)]
async fn a_whole_story_comes_from_jira_and_leaves_no_trace() {
    let (engine, folder) = engine(Answer::Works);
    let before = engine.subscribe().borrow().clone();

    let answer = engine.details(key(), Some(4)).await;

    assert_eq!(answer, Ok(Box::new(details())));
    assert!(Arc::ptr_eq(&before, &engine.subscribe().borrow()));
    let files = std::fs::read_dir(folder.path()).expect("folder");
    for file in files {
        let bytes = std::fs::read(file.expect("file").path()).expect("read");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("form.png"), "nothing is saved");
    }
}

#[tokio::test(start_paused = true)]
async fn a_failure_says_why_in_plain_words() {
    let busy = PortError::Refused("PAY-1 doesn't exist.".into());
    for (answer, text) in [
        (Answer::Fails(PortError::Offline), "You're offline."),
        (Answer::Fails(busy), "PAY-1 doesn't exist."),
        (
            Answer::Panics,
            "Jira couldn't be read because of a bug in cruisectl. Please report this.",
        ),
        (Answer::Never, "Jira didn't answer in time."),
    ] {
        let (engine, _folder) = engine(answer);
        let start = Instant::now();

        let expected = Err(Unread::for_now(text));
        assert_eq!(engine.details(key(), Some(4)).await, expected);

        assert!(start.elapsed().as_secs() <= 20);
    }
}
