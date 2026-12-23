//! A disk that does not answer at all, or later than anyone waits.

use std::sync::mpsc::{Sender, channel};
use std::time::Instant;

use super::noted::{UNKNOWN, hold, rows, start_saving};
use super::slow_disk::{NOT_LOGGED, unlock, until_saving};
use super::*;
use crate::domain::Stage;
use crate::engine::trouble::Source;

/// Longer than an action waits for its entry.
const TOO_LONG: Duration = Duration::from_secs(16);

/// The disk does nothing until the sender is dropped.
pub async fn hang(t: &Setup) -> Sender<()> {
    let (release, released) = channel();
    let disk = t.engine.lock().store.clone();
    disk.save(Source::SavedPrs, "the pull requests", move |_| {
        // It only ends because the sender is gone.
        let _ = released.recv();
        Ok(())
    });
    t.engine.save(&disk);
    until_saving(t).await;
    release
}

/// The clock does not go on by itself while something is saved.
async fn until_refused(task: JoinHandle<ActionOutcome>) {
    tokio::time::advance(TOO_LONG).await;
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(task.is_finished(), "the action still waits");
    let outcome = task.await.expect("act");
    assert!(matches!(&outcome, Failed(text) if text.starts_with(NOT_LOGGED)));
}

#[tokio::test(start_paused = true)]
async fn an_action_does_not_wait_forever_for_the_disk() {
    let t = synced_engine().await;
    let release = hang(&t).await;
    let task = start_saving(&t, move_to("PAY-142", "Done")).await;

    until_refused(task).await;

    assert_eq!(t.column("PAY-142"), "In Progress");
    drop(release);
    assert_eq!(
        t.act(move_to("PAY-151", "Done")).await,
        done("Moved PAY-151 to Done.")
    );
    assert_eq!(t.fake.changes().len(), 1, "only the second one was sent");
    let rows = rows(&t);
    let stages: Vec<_> = rows
        .iter()
        .map(|row| (row.id.is_some(), row.stage))
        .collect();
    let expected = [
        (false, Stage::Finished),
        (true, Stage::Sent),
        (true, Stage::Finished),
    ];
    assert_eq!(stages, expected);
}

/// The entry says that the action is sent, so another one has to correct it.
#[tokio::test(start_paused = true)]
async fn an_entry_that_is_saved_too_late_is_closed_as_not_sent() {
    let t = synced_engine().await;
    let other = hold(&t);
    let task = start_saving(&t, move_to("PAY-142", "Done")).await;
    until_saving(&t).await;

    until_refused(task).await;

    unlock(&other);
    let disk = t.engine.lock().store.clone();
    disk.until_idle().await;
    let next = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let log = next.subscribe().borrow().log.clone();
    assert_eq!(log.len(), 1);
    assert!(log[0].result.starts_with(NOT_LOGGED), "{:?}", log[0]);
    assert_ne!(log[0].result, UNKNOWN);
    let rows = rows(&t);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].id.is_some() && rows[0].id == rows[1].id);
    assert!(t.fake.changes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_action_does_not_wait_for_a_board_that_cannot_be_saved() {
    let t = synced_engine().await;
    t.moved_elsewhere("PAY-151", "In Progress", "Done").await;
    let other = hold(&t);
    t.engine.sync().await;
    until_saving(&t).await;
    let start = Instant::now();

    let task = start_saving(&t, move_to("PAY-142", "Done")).await;
    task.await.expect("act");

    // Its own save takes five seconds, and so would the one of the board.
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(8), "{elapsed:?}");
    unlock(&other);
    t.engine.saved().await;
    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    assert_eq!(again.subscribe().borrow().stories, t.now().stories);
}
