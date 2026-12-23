//! Keys that are held down while Jira is slow: the real engine behind the UI.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cruisectl::demo;
use cruisectl::domain::*;
use cruisectl::engine::Engine;
use cruisectl::ports::{
    Ask, Fetched, Jira, PortError, Ports, RankMove, Refusal, SprintMove, StatusMove, Unplanned,
};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::store::Store;
use cruisectl::ui::app::Effect;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use uuid::Uuid;

use super::lists::*;
use super::support::*;

/// Takes 700 ms for every change.
struct SlowJira(Arc<dyn Jira>);

async fn slowly<T>(change: impl Future<Output = T>) -> T {
    sleep(Duration::from_millis(350)).await;
    let answer = change.await;
    sleep(Duration::from_millis(350)).await;
    answer
}

#[async_trait]
impl Jira for SlowJira {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        self.0.fetch(ask).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.0.details(key, known).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        slowly(self.0.move_story(change)).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        slowly(self.0.rank(change)).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        slowly(self.0.set_sprint(change)).await
    }
}

/// The virtual clock jumps to whatever happens next.
fn with_paused_clock(test: impl Future<Output = ()>) {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_time().start_paused(true).build();
    runtime.expect("runtime").block_on(test);
}

struct World {
    ui: Ui,
    engine: Engine,
    me: Uuid,
    jira: Arc<dyn Jira>,
    sent: VecDeque<(u64, JoinHandle<ActionOutcome>)>,
    _folder: tempfile::TempDir,
}

impl World {
    async fn new(command: &str, data: &Snapshot) -> Self {
        let real = demo::ports(now());
        let jira = real.jira.clone();
        let ports = Ports {
            jira: Arc::new(SlowJira(real.jira)),
            ..real
        };
        let folder = tempfile::tempdir().expect("temp dir");
        let store = Store::open(&folder.path().join("data.db")).expect("open");
        let engine = Engine::new(ports, store, true);
        engine.sync().await;
        let mut world = Self {
            ui: open(command, data.clone()),
            engine,
            me: Uuid::new_v4(),
            jira,
            sent: VecDeque::new(),
            _folder: folder,
        };
        world.catch_up().await;
        world
    }

    /// Presses the key, and hands over what the engine has to say after a while.
    async fn press(&mut self, key: &str, then: u64) {
        for effect in self.ui.keys(key) {
            let Effect::Send(ToEngine::Act {
                id,
                account,
                action,
                confirmed,
            }) = effect
            else {
                panic!("{effect:?}");
            };
            let (engine, me) = (self.engine.clone(), self.me);
            let task = async move {
                engine
                    .act_for(account.as_ref(), me, id, action, confirmed)
                    .await
            };
            self.sent.push_back((id, tokio::spawn(task)));
        }
        sleep(Duration::from_millis(then)).await;
    }

    async fn catch_up(&mut self) {
        let shown = self.engine.subscribe().borrow().as_ref().clone();
        self.ui.app.on_message(ToUi::Snapshot(Box::new(shown)));
        for (id, task) in std::mem::take(&mut self.sent) {
            if task.is_finished() {
                let answer = task.await.expect("act");
                self.ui.app.on_message(outcome(id, answer));
            } else {
                self.sent.push_back((id, task));
            }
        }
        self.ui.buffer();
    }

    async fn in_jira(&self, name: &str) -> (usize, usize) {
        let data = self.jira.fetch(&Ask::everything()).await.expect("fetch");
        let data = data.data.expect("data");
        let find = |story: &&Story| story.key.0 == name;
        let story = data.stories.iter().find(find).expect("known").clone();
        let mut list: Vec<_> = data.stories.iter().collect();
        list.retain(|other| other.sprint == story.sprint);
        list.sort_by_key(|other| other.rank);
        let place = list.iter().position(|other| other.key == story.key);
        (place.expect("in its list"), list.len())
    }
}

/// Of the ten stories in the sprint, nine presses lead from one end to the
/// other, however slow Jira is. Only the next press says that it is the end.
#[test]
fn a_story_that_is_ranked_quickly_stops_exactly_at_the_end() {
    let data = snapshot();
    with_paused_clock(async {
        for (name, key, end, says) in [
            ("PAY-155", "J", 9, " Already last."),
            ("PAY-130", "K", 0, " Already first."),
        ] {
            for pause in [30, 300, 900] {
                let mut world = World::new(":backlog", &data).await;
                go_to(&mut world.ui, name);
                for number in 1..=9 {
                    world.press(key, pause).await;
                    assert_ne!(world.ui.bottom(), says, "press {number}");
                    world.catch_up().await;
                }
                for _ in 0..3 {
                    world.press(key, 0).await;
                    assert_eq!(world.ui.bottom(), says, "every {pause} ms");
                }
                sleep(Duration::from_secs(5)).await;
                world.catch_up().await;
                assert_eq!(world.in_jira(name).await, (end, 10));
                assert!(world.sent.is_empty());
            }
        }
    });
}

#[test]
fn a_card_that_is_moved_quickly_stops_exactly_at_the_outer_column() {
    let data = snapshot();
    with_paused_clock(async {
        for pause in [30, 300, 900] {
            let mut world = World::new(":board", &data).await;
            for _ in 0..3 {
                world.press("L", pause).await;
                assert!(!world.ui.shows("There is no column"));
                world.catch_up().await;
            }
            world.press("L", 0).await;
            assert_eq!(world.ui.bottom(), " There is no column to the right.");
            sleep(Duration::from_secs(5)).await;
            world.catch_up().await;
            let stories = world.jira.fetch(&Ask::everything()).await.expect("fetch");
            let stories = stories.data.expect("data").stories;
            let moved = stories.iter().find(|story| story.key.0 == "PAY-155");
            assert_eq!(moved.expect("known").status, status("Done"));
        }
    });
}

/// Presses that arrive before the engine has shown the last one count once, but
/// they never claim an end that is not there.
#[test]
fn presses_before_the_answer_of_the_engine_claim_nothing() {
    let data = snapshot();
    with_paused_clock(async {
        let mut world = World::new(":backlog", &data).await;
        go_to(&mut world.ui, "PAY-129");
        for _ in 0..4 {
            world.press("J", 0).await;
            assert_ne!(world.ui.bottom(), " Already last.");
        }
        sleep(Duration::from_millis(1)).await;
        world.catch_up().await;

        world.press("J", 0).await;

        assert_eq!(world.ui.bottom(), " Already last.");
        sleep(Duration::from_secs(5)).await;
        world.catch_up().await;
        assert_eq!(world.in_jira("PAY-129").await.0, 9);
    });
}
