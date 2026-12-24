//! Every action is saved before Jira gets it, so that a crash hides nothing.

use std::slice;
use std::sync::Mutex;

use async_trait::async_trait;
use rusqlite::Connection;

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::{LogEntry, Stage, StoryDetails};
use crate::ports::{
    Ask, Fetched, Jira, PortError, Ports, RankMove, Refusal, SprintMove, Unplanned,
};

pub const UNKNOWN: &str = "cruisectl ended before it could save the result, so it's unclear whether \
    this worked. After the next sync, the board shows what Jira says.";
const NOT_LOGGED: &str = "The action log couldn't be saved, so this wasn't sent to Jira.";

/// Every row of the log as it was written, oldest first.
pub fn rows(t: &Setup) -> Vec<LogEntry> {
    let database = Connection::open(database(&t.dir)).expect("open");
    let sql = "SELECT entry FROM action_log ORDER BY seq";
    let mut query = database.prepare(sql).expect("prepare");
    let rows = query.query_map([], |row| row.get::<_, String>(0));
    let rows = rows.expect("query").map(|row| row.expect("row"));
    rows.map(|row| serde_json::from_str(&row).expect("entry"))
        .collect()
}

fn stages(t: &Setup) -> Vec<Stage> {
    rows(t).iter().map(|entry| entry.stage).collect()
}

pub fn run_sql(t: &Setup, sql: &str) {
    let other = Connection::open(database(&t.dir)).expect("open");
    other.execute_batch(sql).expect(sql);
}

const SENT: Stage = Stage::Sent;
const FINISHED: Stage = Stage::Finished;

pub const BREAK: &str = "ALTER TABLE action_log RENAME TO gone";
pub const REPAIR: &str = "ALTER TABLE gone RENAME TO action_log";

/// The old engine never hears of it, as after a crash.
fn restart(t: &Setup) -> Engine {
    Engine::new(t.fake.ports(), open_store(&t.dir), true)
}

fn log_of(engine: &Engine) -> Vec<LogEntry> {
    engine.subscribe().borrow().log.clone()
}

/// Looks at the saved log at the very moment when Jira gets a change.
pub struct Witness {
    fake: Arc<Fake>,
    database: PathBuf,
    pub seen: Mutex<Vec<Vec<LogEntry>>>,
}

impl Witness {
    fn look(&self) {
        let store = Store::open(&self.database).expect("open");
        let log = store.recent_log(100).expect("read the log").items;
        self.seen.lock().expect("lock").push(log);
    }
}

#[async_trait]
impl Jira for Witness {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        Jira::fetch(&*self.fake, ask).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.fake.details(key, known).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        self.look();
        self.fake.move_story(change).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.look();
        self.fake.rank(change).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        self.look();
        self.fake.set_sprint(change).await
    }
}

pub async fn watched_engine() -> (Setup, Arc<Witness>) {
    let t = new_engine();
    let witness = Arc::new(Witness {
        fake: t.fake.clone(),
        database: database(&t.dir),
        seen: Mutex::default(),
    });
    let ports = Ports {
        jira: witness.clone(),
        ..t.fake.ports()
    };
    let engine = Engine::new(ports, open_store(&t.dir), true);
    let t = Setup { engine, ..t };
    t.engine.sync().await;
    (t, witness)
}

#[tokio::test(start_paused = true)]
async fn sent_is_saved_before_jira_is_called() {
    let (t, witness) = watched_engine().await;

    t.act(move_to("PAY-142", "Done")).await;
    t.act(rank("PAY-151", None)).await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;

    let seen = witness.seen.lock().expect("lock").clone();
    let newest: Vec<_> = seen
        .iter()
        .map(|log| {
            let entry = log.first().expect("an entry");
            assert!(entry.id.is_some() && entry.result.is_empty(), "{entry:?}");
            (entry.what.as_str(), entry.target.as_deref(), entry.stage)
        })
        .collect();
    assert_eq!(
        newest,
        [
            ("move to Done", Some("PAY-142"), Stage::Sent),
            ("move to the end", Some("PAY-151"), Stage::Sent),
            ("move to Sprint 43", Some("PAY-155"), Stage::Sent),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_result_belongs_to_the_same_line() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = t.start(move_to("PAY-142", "Done")).await;
    let running = t.now().log.clone();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].stage, Stage::Sent);

    let second = t.start(move_to("PAY-151", "Done")).await;
    first.await.expect("act");
    second.await.expect("act");
    t.engine.saved().await;

    let log = t.now().log.clone();
    let targets: Vec<_> = log.iter().map(|entry| entry.target.as_deref()).collect();
    assert_eq!(targets, [Some("PAY-151"), Some("PAY-142")]);
    let finished = LogEntry {
        result: "ok".into(),
        stage: Stage::Finished,
        ..running[0].clone()
    };
    assert_eq!(log[1], finished);
    assert_ne!(log[0].id, log[1].id);
    assert_eq!(rows(&t).len(), 4);
}

#[tokio::test(start_paused = true)]
async fn an_action_without_a_result_is_unknown_after_a_restart() {
    let t = synced_engine().await;
    t.fake.on_change(after(10));
    t.start(move_to("PAY-142", "Done")).await;
    let sent = t.now().log[0].clone();
    assert_eq!(rows(&t), slice::from_ref(&sent));

    let first = restart(&t);

    let unknown = LogEntry {
        result: UNKNOWN.into(),
        stage: Stage::Finished,
        ..sent.clone()
    };
    assert_eq!(log_of(&first), slice::from_ref(&unknown));
    assert_eq!(rows(&t), [sent, unknown.clone()]);
    first.sync().await;
    assert_eq!(t.fake.changes().len(), 1, "never sent again");

    let second = restart(&t);

    assert_eq!(log_of(&second), [unknown]);
    assert_eq!(rows(&t).len(), 2, "closed only once");
}

#[tokio::test(start_paused = true)]
async fn an_unknown_action_that_cannot_be_closed_is_closed_later() {
    let t = synced_engine().await;
    t.fake.on_change(after(10));
    t.start(move_to("PAY-142", "Done")).await;
    run_sql(
        &t,
        "INSERT INTO action_log (entry) VALUES ('damaged');
         CREATE TRIGGER block BEFORE INSERT ON action_log
         BEGIN SELECT RAISE(ABORT, 'blocked'); END",
    );

    let first = restart(&t);

    assert_eq!(log_of(&first)[0].result, UNKNOWN);
    let problems = first.subscribe().borrow().problems.clone();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("Could not save the action log"));
    assert!(problems[1].starts_with("Could not read 1 entry"));

    run_sql(&t, "DROP TRIGGER block");
    first.sync().await;
    first.saved().await;

    let saved = open_store(&t.dir).recent_log(9).expect("log").items;
    assert_eq!(saved, log_of(&first));
}

#[tokio::test(start_paused = true)]
async fn an_action_is_not_sent_if_it_cannot_be_logged() {
    let t = synced_engine().await;
    let before = t.now().stories.clone();
    run_sql(&t, BREAK);

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    let Failed(text) = &outcome else {
        panic!("{outcome:?}")
    };
    assert!(text.starts_with(NOT_LOGGED), "{text}");
    assert!(text.contains("check the disk space"), "{text}");
    assert!(text.ends_with("Nothing was changed."), "{text}");
    assert!(t.fake.changes().is_empty());
    assert_eq!(t.now().stories, before);
    assert!(t.pending().is_empty());
    let log = t.now().log.clone();
    assert_eq!(log.len(), 1);
    assert_eq!((&log[0].result, log[0].stage), (text, Stage::Finished));
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));

    run_sql(&t, REPAIR);
    let again = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(again, done("Moved PAY-142 to Done."));
    // What was not sent must not look as if it was.
    assert_eq!(stages(&t), [FINISHED, FINISHED, SENT, FINISHED]);
}

#[tokio::test(start_paused = true)]
async fn what_waits_for_an_action_that_cannot_be_logged_is_dropped() {
    let t = synced_engine().await;
    run_sql(&t, BREAK);
    let (engine, me) = (t.engine.clone(), t.me);
    let first = async { engine.act(me, 0, move_to("PAY-155", "Done"), true).await };
    let second = async { engine.act(me, 0, rank("PAY-155", None), true).await };

    let (first, second) = tokio::join!(first, second);

    assert!(matches!(first, Failed(text) if text.starts_with(NOT_LOGGED)));
    assert!(matches!(second, Failed(text) if text.contains("wasn't sent")));
    assert!(t.fake.changes().is_empty());
    assert!(t.pending().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_result_that_cannot_be_saved_is_saved_with_the_next_action() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;
    run_sql(&t, BREAK);

    let outcome = task.await.expect("act");
    t.engine.saved().await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
    assert_eq!(t.now().log[0].result, "ok");
    let problems = t.now().problems.clone();
    assert!(problems[0].starts_with("Could not save the action log"));

    run_sql(&t, REPAIR);
    let next = t.start(move_to("PAY-151", "Done")).await;

    assert_eq!(stages(&t), [SENT, FINISHED, SENT]);
    next.await.expect("act");
    t.engine.saved().await;
    assert!(t.now().problems.is_empty());
    assert_eq!(log_of(&restart(&t)), t.now().log);
}

#[tokio::test(start_paused = true)]
async fn an_undo_has_its_own_line_whatever_its_number_of_steps() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    let calls = t.fake.changes().len();

    t.undo().await;

    assert!(t.fake.changes().len() > calls + 1, "several steps");
    let log = t.now().log.clone();
    let whats: Vec<_> = log.iter().map(|entry| entry.what.as_str()).collect();
    assert_eq!(whats, ["undo: move to Sprint 42", "move to Sprint 43"]);
    assert_ne!(log[0].id, log[1].id);
    assert_eq!(stages(&t), [SENT, FINISHED, SENT, FINISHED]);
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_a_crash_cut_off_is_unknown() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(after(1));
    t.start(t.latest_undo()).await;
    wait_ms(1_500).await;
    let calls = t.fake.changes().len();
    assert_eq!(calls, 3, "in the second step");

    let restarted = restart(&t);

    let log = log_of(&restarted);
    let results: Vec<_> = log.iter().map(|entry| entry.result.as_str()).collect();
    assert_eq!(results, [UNKNOWN, "ok"]);
    assert!(log[0].what.starts_with("undo: "));
}

#[tokio::test(start_paused = true)]
async fn what_was_dropped_before_it_was_sent_has_only_a_result() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;
    t.engine.forget_client(t.me);

    t.engine.give_up_running();

    first.await.expect("act");
    second.await.expect("act");
    t.engine.saved().await;
    let rows = rows(&t);
    assert_eq!(rows.len(), 3);
    assert_eq!((rows[1].stage, rows[1].id), (Stage::Finished, None));
    assert_eq!((rows[0].id, rows[2].stage), (rows[2].id, Stage::Finished));
    assert_eq!(t.now().log.len(), 2);
}

/// Holds the database, so that nobody can write.
pub fn hold(t: &Setup) -> Connection {
    let other = Connection::open(database(&t.dir)).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    other
}

/// Starts the action. Time stands still while it is saved.
pub async fn start_saving(t: &Setup, action: Action) -> JoinHandle<ActionOutcome> {
    let (engine, me) = (t.engine.clone(), t.me);
    let task = tokio::spawn(async move { engine.act(me, 0, action, true).await });
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    task
}

#[tokio::test(start_paused = true)]
async fn a_slow_disk_does_not_hold_up_the_engine() {
    let t = synced_engine().await;
    let other = hold(&t);
    let task = start_saving(&t, move_to("PAY-142", "Done")).await;

    // This needs the state, and gets it although the disk is busy.
    assert_eq!(t.engine.busy_sessions(), 0);
    assert_eq!(t.pending(), ["PAY-142"]);
    assert!(t.fake.changes().is_empty());
    other.execute_batch("ROLLBACK").expect("unlock");

    assert_eq!(task.await.expect("act"), done("Moved PAY-142 to Done."));
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_entry_is_saved_keeps_the_order() {
    let t = synced_engine().await;
    let other = hold(&t);
    let task = start_saving(&t, move_to("PAY-142", "Done")).await;
    let unlock = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        other.execute_batch("ROLLBACK").expect("unlock");
    });

    t.engine.give_up_running();

    unlock.join().expect("unlock");
    let text = "This wasn't sent to Jira. Nothing was changed.";
    assert_eq!(task.await.expect("act"), failed(text));
    wait_ms(60_000).await;
    assert!(t.fake.changes().is_empty());
    assert_eq!(stages(&t), [Stage::Sent, Stage::Finished]);
    assert_eq!(log_of(&restart(&t)), t.now().log);
}

#[tokio::test(start_paused = true)]
async fn a_refused_action_keeps_its_line() {
    let t = synced_engine().await;
    t.fake
        .on_change(failing(PortError::Refused("No.\nNever.".into())));

    t.act(move_to("PAY-142", "Done")).await;
    t.fake.on_change(Reply::default());

    let log = t.now().log.clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].result, "No. Never.");
    assert_eq!(rows(&t).len(), 2);
}
