//! The engine goes on while the database is locked, for a while or for good.

use std::time::Instant;

use rusqlite::Connection;

use super::fake::{after, failing};
use super::noted::{hold, rows, start_saving};
use super::*;
use crate::domain::Stage;
use crate::engine::trouble::Source;
use crate::ports::PortError;
use crate::store::Meta;

pub const NOT_LOGGED: &str = "The action log couldn't be saved, so this wasn't sent to Jira.";
/// Much less than a save waits for a locked database, and enough for a computer
/// that is busy.
const AT_ONCE: Duration = Duration::from_secs(1);

/// Returns once a save waits for the locked database.
pub async fn until_saving(t: &Setup) {
    let start = Instant::now();
    while !t.engine.lock().store.is_in_use() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "nothing is saved"
        );
        std::thread::sleep(Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
}

/// Waits for the task, and returns the longest time that nobody else could run.
async fn longest_pause<T>(task: &JoinHandle<T>) -> Duration {
    let mut longest = Duration::ZERO;
    let mut last = Instant::now();
    while !task.is_finished() {
        std::thread::sleep(Duration::from_millis(1));
        tokio::task::yield_now().await;
        longest = longest.max(last.elapsed());
        last = Instant::now();
    }
    longest
}

pub fn unlock(other: &Connection) {
    other.execute_batch("ROLLBACK").expect("unlock");
}

#[tokio::test(start_paused = true)]
async fn a_second_action_is_shown_while_the_first_one_is_saved() {
    let t = synced_engine().await;
    let other = hold(&t);
    let first = start_saving(&t, move_to("PAY-142", "Done")).await;
    until_saving(&t).await;
    let start = Instant::now();

    let second = start_saving(&t, move_to("PAY-151", "Done")).await;

    assert_eq!(t.pending(), ["PAY-142", "PAY-151"]);
    assert_eq!(t.column("PAY-151"), "Done");
    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    assert!(t.fake.changes().is_empty());
    unlock(&other);
    assert_eq!(first.await.expect("act"), done("Moved PAY-142 to Done."));
    assert_eq!(second.await.expect("act"), done("Moved PAY-151 to Done."));
}

#[tokio::test(start_paused = true)]
async fn a_database_that_stays_locked_refuses_actions_but_stops_nothing() {
    let t = synced_engine().await;
    let _other = hold(&t);
    let first = start_saving(&t, move_to("PAY-142", "Done")).await;
    until_saving(&t).await;
    let start = Instant::now();
    let second = start_saving(&t, move_to("PAY-151", "Done")).await;

    let pauses = [longest_pause(&first).await, longest_pause(&second).await];

    assert!(pauses.iter().all(|pause| *pause < AT_ONCE), "{pauses:?}");
    // Both fail together, not one after the other.
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(9), "{elapsed:?}");
    for task in [first, second] {
        let outcome = task.await.expect("act");
        assert!(matches!(&outcome, Failed(text) if text.starts_with(NOT_LOGGED)));
    }
    assert!(t.pending().is_empty() && t.fake.changes().is_empty());
    assert_eq!(t.column("PAY-142"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn a_sync_does_not_wait_for_a_locked_database() {
    let t = synced_engine().await;
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    let other = hold(&t);
    let start = Instant::now();

    t.engine.sync().await;

    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    assert_eq!(t.column("PAY-142"), "Done");
    until_saving(&t).await;
    unlock(&other);
    t.engine.saved().await;
    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    assert_eq!(again.subscribe().borrow().stories, t.now().stories);
}

fn saved_meta(t: &Setup) -> Meta {
    let meta = open_store(&t.dir).load_meta().expect("load");
    meta.expect("saved")
}

/// The board still waits for the disk when only its age is new.
#[tokio::test(start_paused = true)]
async fn an_age_that_is_due_leaves_a_waiting_board_alone() {
    let t = synced_engine().await;
    let other = hold(&t);
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    t.engine.sync().await;
    until_saving(&t).await;
    // The first one is just being saved, so this one has to wait.
    t.moved_elsewhere("PAY-151", "In Progress", "Done").await;
    t.engine.sync().await;
    std::thread::sleep(Duration::from_millis(2));
    t.engine.sync().await;
    t.engine.lock().save_age();

    unlock(&other);
    t.engine.saved().await;

    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    assert_eq!(again.subscribe().borrow().stories, t.now().stories);
    assert_eq!(saved_meta(&t).synced_at, t.now().synced_at);
}

/// Only then the next fetch without news saves it.
#[tokio::test(start_paused = true)]
async fn an_age_that_could_not_be_saved_is_due_at_once() {
    let t = synced_engine().await;
    let other = Connection::open(database(&t.dir)).expect("open");
    let run = |sql: &str| other.execute_batch(sql).expect("run");
    wait_ms(301_000).await;
    run("ALTER TABLE cache RENAME TO gone");
    t.engine.sync().await;
    t.engine.saved().await;
    let problems = t.now().problems.clone();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("Could not save the age of the board: "));
    run("ALTER TABLE gone RENAME TO cache");

    t.engine.sync().await;
    t.engine.saved().await;

    assert!(t.now().problems.is_empty(), "{:?}", t.now().problems);
    assert_eq!(saved_meta(&t).synced_at, t.now().synced_at);
}

/// The result, the board, and what is dropped with its client gone.
#[tokio::test(start_paused = true)]
async fn an_end_with_dropped_changes_does_not_wait_for_a_locked_database() {
    let t = synced_engine().await;
    let refused = PortError::Refused("No.".into());
    t.fake.on_change(super::fake::Reply {
        delay: Duration::from_secs(1),
        ..failing(refused)
    });
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;
    t.engine.forget_client(t.me);
    let other = hold(&t);
    let start = Instant::now();

    first.await.expect("act");
    second.await.expect("act");

    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    assert_eq!(t.now().log.len(), 2);
    until_saving(&t).await;
    unlock(&other);
    t.engine.saved().await;
    assert_eq!(rows(&t).len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_stop_does_not_wait_for_a_locked_database() {
    let t = synced_engine().await;
    t.fake.on_change(after(10));
    let task = t.start(move_to("PAY-142", "Done")).await;
    let other = hold(&t);
    let start = Instant::now();

    t.engine.give_up_running();

    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    task.await.expect("act");
    until_saving(&t).await;
    unlock(&other);
    t.engine.saved().await;
    let stages: Vec<_> = rows(&t).iter().map(|entry| entry.stage).collect();
    assert_eq!(stages, [Stage::Sent, Stage::Finished]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_action_is_not_saved_again_at_once() {
    let t = synced_engine().await;
    let other = hold(&t);
    let start = Instant::now();
    let task = start_saving(&t, move_to("PAY-142", "Done")).await;
    task.await.expect("act");

    wait_ms(1).await;

    // One try takes five seconds.
    assert!(start.elapsed() < Duration::from_secs(8));

    assert!(!t.engine.lock().store.is_in_use());
    unlock(&other);
    wait_ms(1_000).await;
    assert!(rows(&t).is_empty(), "nobody asked for another save");
    t.engine.sync().await;
    t.engine.saved().await;
    assert_eq!(rows(&t).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_save_that_panics_does_not_end_the_saving() {
    let t = synced_engine().await;
    let panics = |_: &mut Store| panic!("a save panics on purpose");
    let disk = t.engine.lock().store.clone();
    disk.save(Source::SavedPrs, "the pull requests", panics);
    t.engine.saved().await;

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
    assert_eq!(rows(&t).len(), 2);
    assert_eq!(disk.close(), ["the pull requests"]);
}
