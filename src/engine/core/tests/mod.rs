//! What the tests of the engine share: an engine on made-up data.

mod actions;
mod answers;
mod create;
mod crossing;
mod deeds;
mod dropped;
mod edit;
mod fake;
mod fake_hands;
mod github;
mod hanging_disk;
mod kanban;
mod kept;
mod last;
mod last_save;
mod links;
mod log;
mod login;
mod long_log;
mod missing;
mod news;
mod not_yet;
mod noted;
mod noted_anyway;
mod old_stories;
mod order;
mod overtaken;
mod pace;
mod partly;
mod post;
mod questions;
mod races;
mod random;
mod refused_undo;
mod shape;
mod silence;
mod slow_disk;
mod sprint_guards;
mod sprints;
mod steps;
mod stop;
mod sync;
mod trouble;
mod undo;
mod undo_offer;
mod waiting;
mod works;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use self::fake::Fake;
use super::Engine;
use crate::cli::Service;
use crate::domain::samples::status;
use crate::domain::{Action, IssueId, Snapshot, Status, Story, StoryKey};
use crate::engine::board::Step;
use crate::engine::call::Call;
use crate::engine::pace::By;
use crate::engine::sync::Feed;
use crate::ports::{PortError, StatusMove};
use crate::protocol::ActionOutcome::{self, Done, Failed, NeedsConfirmation};
use crate::protocol::UndoOffer;
use crate::store::Store;

const LISTS: [Option<u64>; 3] = [None, Some(42), Some(43)];
const OFFLINE: &str = "You're offline. Nothing was changed.";
const NOTHING_TO_UNDO: &str = "Nothing to undo.";
const UNDO_GONE: &str = "This change can't be undone any more. Nothing was undone.";

struct Setup {
    engine: Engine,
    fake: Arc<Fake>,
    me: Uuid,
    dir: TempDir,
}

/// An engine that has not synced yet. It leaves no pause between two fetches,
/// so that they meet the changes at more moments.
fn new_engine() -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let fake = Fake::new();
    let engine = Engine::with_pause(fake.ports(), open_store(&dir), true, Duration::ZERO);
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
    setup.engine.saved().await;
    setup
}

/// With the pauses between fetches that users have too.
async fn polite_engine() -> Setup {
    let t = new_engine();
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let t = Setup { engine, ..t };
    t.engine.sync().await;
    t.engine.saved().await;
    t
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
        let outcome = self.engine.act(self.me, 0, action, true).await;
        self.engine.saved().await;
        outcome
    }

    async fn undo(&self) -> ActionOutcome {
        self.act(self.latest_undo()).await
    }

    fn offer(&self) -> Option<UndoOffer> {
        self.engine.undo_offer(self.me)
    }

    /// What `u` sends now. No change has the number 0.
    fn latest_undo(&self) -> Action {
        Action::undo(self.offer().map_or(0, |offer| offer.change))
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

    /// As the user asks for it, which also tries a rejected login again.
    async fn sync_by_hand(&self) {
        let by = By::User(Instant::now());
        self.engine.sync_feed(Feed::Jira, by).await;
    }

    async fn start_sync_by_hand(&self) -> JoinHandle<()> {
        let engine = self.engine.clone();
        let by = By::User(Instant::now());
        let task = tokio::spawn(async move { engine.sync_feed(Feed::Jira, by).await });
        wait_ms(1).await;
        task
    }

    fn story(&self, name: &str) -> Story {
        let now = self.now();
        let story = now.stories.iter().find(|story| story.key == key(name));
        story.expect("story is on the board").clone()
    }

    fn column(&self, name: &str) -> String {
        let now = self.now();
        let column = now.column_of(&self.story(name)).expect("on a column");
        now.columns[column].name.clone()
    }

    fn status(&self, name: &str) -> String {
        self.story(name).status.name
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
        ranked(self.fake.stories().await, sprint)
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
        let stories = self.fake.stories().await;
        let step = match action {
            Action::Rank { key, before } => Step::rank(&stories, key, before),
            Action::SetSprint { keys, sprint } => Step::sprint(&stories, keys, sprint),
            other => panic!("{other:?}"),
        };
        let call = Call::of(&step, &stories).expect("known stories");
        call.send(&*self.fake.world.jira).await.expect("change");
    }

    /// Someone else moves the story in Jira.
    async fn moved_elsewhere(&self, name: &str, from: &str, to: &str) {
        self.try_elsewhere(name, from, to).await.expect("move");
    }

    async fn try_elsewhere(&self, name: &str, from: &str, to: &str) -> Result<Status, PortError> {
        let change = StatusMove {
            id: issue(name),
            key: key(name),
            expected: status(from).id,
            to: vec![status(to).id],
            via: None,
            fields: Vec::new(),
        };
        self.fake.world.jira.move_story(&change).await
    }
}

fn ranked(mut stories: Vec<Story>, sprint: Option<u64>) -> Vec<String> {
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

/// The ID that the demo gives this story.
fn issue(name: &str) -> IssueId {
    IssueId(name.replace("PAY-", "10"))
}

/// Into the column whose first status has the same name.
fn move_to(name: &str, column: &str) -> Action {
    Action::move_story(key(name), status(column).id)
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

fn is_undo(action: &Action) -> bool {
    matches!(action, Action::Undo { .. })
}

fn done(text: &str) -> ActionOutcome {
    Done(text.into())
}

fn failed(text: &str) -> ActionOutcome {
    Failed(text.into())
}

/// The story with this key is in the way.
fn busy(name: &str) -> ActionOutcome {
    let text = format!("{name} is still being changed. Try again in a moment.");
    ActionOutcome::Busy(text)
}

fn asks(text: &str) -> ActionOutcome {
    NeedsConfirmation(text.into())
}
