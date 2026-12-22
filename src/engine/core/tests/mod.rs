//! What the tests of the engine share: an engine on made-up data.

mod actions;
mod dropped;
mod fake;
mod log;
mod order;
mod overtaken;
mod partly;
mod races;
mod random;
mod steps;
mod stop;
mod sync;
mod trouble;
mod undo;
mod waiting;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use uuid::Uuid;

use self::fake::Fake;
use super::Engine;
use crate::domain::{Action, Snapshot, StoryKey};
use crate::protocol::ActionOutcome::{self, Done, Failed, NeedsConfirmation};
use crate::store::Store;

const LISTS: [Option<u64>; 3] = [None, Some(42), Some(43)];
const OFFLINE: &str = "You're offline. Nothing was changed.";
const NOTHING_TO_UNDO: &str = "Nothing to undo.";

struct Setup {
    engine: Engine,
    fake: Arc<Fake>,
    me: Uuid,
    dir: TempDir,
}

/// An engine that has not synced yet.
fn new_engine() -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let fake = Fake::new();
    let engine = Engine::new(fake.ports(), open_store(&dir), true);
    Setup {
        engine,
        fake,
        me: Uuid::new_v4(),
        dir,
    }
}

async fn synced_engine() -> Setup {
    let setup = new_engine();
    setup.engine.sync().await;
    setup
}

fn database(dir: &TempDir) -> PathBuf {
    dir.path().join("data.db")
}

fn open_store(dir: &TempDir) -> Store {
    Store::open(&database(dir)).expect("open")
}

impl Setup {
    fn now(&self) -> Arc<Snapshot> {
        self.engine.subscribe().borrow().clone()
    }

    async fn act(&self, action: Action) -> ActionOutcome {
        self.engine.act(self.me, 0, action, true).await
    }

    async fn undo(&self) -> ActionOutcome {
        self.act(Action::Undo).await
    }

    /// Starts the action and returns once it waits for Jira.
    async fn start(&self, action: Action) -> JoinHandle<ActionOutcome> {
        let (engine, me) = (self.engine.clone(), self.me);
        let task = tokio::spawn(async move { engine.act(me, 0, action, true).await });
        wait_ms(1).await;
        task
    }

    async fn start_sync(&self) -> JoinHandle<()> {
        let engine = self.engine.clone();
        let task = tokio::spawn(async move { engine.sync().await });
        wait_ms(1).await;
        task
    }

    fn column(&self, name: &str) -> String {
        let now = self.now();
        let story = now.stories.iter().find(|story| story.key == key(name));
        story.expect("story is on the board").column.clone()
    }

    fn pending(&self) -> Vec<String> {
        self.now().pending.iter().map(StoryKey::to_string).collect()
    }

    /// The keys of a sprint or the backlog in rank order, as the engine shows them.
    fn ranked(&self, sprint: Option<u64>) -> Vec<String> {
        ranked(self.now().stories.clone(), sprint)
    }

    /// The same as Jira has them.
    async fn ranked_in_jira(&self, sprint: Option<u64>) -> Vec<String> {
        let data = self.fake.world.jira.fetch().await.expect("fetch");
        ranked(data.stories, sprint)
    }

    fn fetches(&self) -> usize {
        self.fake.calls().iter().filter(|c| *c == "fetch").count()
    }

    /// Fails unless every list looks as it does in Jira.
    async fn assert_order_as_in_jira(&self, when: &str) {
        for list in LISTS {
            let jira = self.ranked_in_jira(list).await;
            assert_eq!(self.ranked(list), jira, "{when}: {list:?}");
        }
    }

    /// Someone else changes sprint or rank in Jira.
    async fn elsewhere(&self, action: Action) {
        let jira = &self.fake.world.jira;
        match action {
            Action::Rank { key, before } => jira.rank(&key, before.as_ref()).await,
            Action::SetSprint { keys, sprint } => jira.set_sprint(&keys, sprint).await,
            other => panic!("{other:?}"),
        }
        .expect("change");
    }

    /// Someone else moves the story in Jira.
    async fn moved_elsewhere(&self, name: &str, from: &str, to: &str) {
        let jira = &self.fake.world.jira;
        jira.move_story(&key(name), from, to).await.expect("move");
    }
}

fn ranked(mut stories: Vec<crate::domain::Story>, sprint: Option<u64>) -> Vec<String> {
    stories.retain(|story| story.sprint == sprint);
    stories.sort_by_key(|story| story.rank);
    stories.into_iter().map(|story| story.key.0).collect()
}

/// Virtual time: the tests run with a paused clock.
async fn wait_ms(milliseconds: u64) {
    sleep(Duration::from_millis(milliseconds)).await;
}

fn key(name: &str) -> StoryKey {
    StoryKey(name.into())
}

fn move_to(name: &str, column: &str) -> Action {
    Action::MoveStory {
        key: key(name),
        to: column.into(),
    }
}

fn rank(name: &str, before: Option<&str>) -> Action {
    Action::Rank {
        key: key(name),
        before: before.map(key),
    }
}

fn set_sprint(names: &[&str], sprint: Option<u64>) -> Action {
    Action::SetSprint {
        keys: names.iter().map(|name| key(name)).collect(),
        sprint,
    }
}

fn done(text: &str) -> ActionOutcome {
    Done(text.into())
}

fn failed(text: &str) -> ActionOutcome {
    Failed(text.into())
}

fn asks(text: &str) -> ActionOutcome {
    NeedsConfirmation(text.into())
}
