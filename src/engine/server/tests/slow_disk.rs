//! A stop while the database is locked. The clock is real here, because the one
//! of the other tests stands still while something is saved.

use rusqlite::Connection;

use super::*;
use crate::engine::captured::Captured;
use crate::engine::trouble::Source;

/// The line about what may be missing.
fn missing(captured: &Captured) -> String {
    let log = captured.text();
    let line = log.lines().find(|line| line.contains("may not be saved"));
    line.unwrap_or_else(|| panic!("nothing is named in {log:?}"))
        .into()
}

#[tokio::test]
async fn a_stop_with_a_disk_that_hangs_ends_in_time_and_names_what_may_be_missing() {
    let captured = Captured::start();
    let setup = Setup::synced().await;
    let (release, released) = std::sync::mpsc::channel::<()>();
    let disk = setup.server.engine.lock().store.clone();
    disk.save(Source::SavedSessions, "the agent sessions", move |_| {
        // It only ends because the sender is gone.
        let _ = released.recv();
        Ok(())
    });
    setup.server.engine.save(&disk);
    while !disk.is_in_use() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let start = Instant::now();

    setup.server.close().await;

    let elapsed = start.elapsed();
    assert!(elapsed <= FAREWELL + Duration::from_secs(1), "{elapsed:?}");
    let line = missing(&captured);
    assert!(line.contains("the agent sessions"), "{line}");
    drop(release);
}

#[tokio::test]
async fn a_stop_with_a_locked_database_ends_in_time_and_names_what_is_lost() {
    let captured = Captured::start();
    let setup = Setup::synced().await;
    let other = Connection::open(setup.folder.path().join("test.db")).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    setup.server.engine.sync().await;
    let start = Instant::now();

    setup.server.close().await;

    let elapsed = start.elapsed();
    assert!(elapsed <= FAREWELL + Duration::from_secs(1), "{elapsed:?}");
    let line = missing(&captured);
    assert!(line.contains("the board"), "{line}");
    // Nothing goes on in the background.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!setup.server.engine.lock().store.is_in_use());
}

/// The clock jumps as long as Jira is waited for. Once the last save begins, it
/// is the real one.
#[tokio::test(start_paused = true)]
async fn a_stop_ends_in_time_if_jira_hangs_and_the_database_is_locked() {
    let setup = Setup::synced().await;
    let engine = setup.server.engine.clone();
    engine.saved().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    setup.jira.fetches_hang.store(true, Ordering::SeqCst);
    let start = Instant::now();
    send(&mut client, act(1, move_to("Done"))).await;
    until_pending(&setup, true).await;
    engine.saved().await;
    let other = Connection::open(setup.folder.path().join("test.db")).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    let real_time = async {
        engine.wait_for_stop().await;
        tokio::time::resume();
    };

    tokio::join!(setup.server.close(), real_time);

    let elapsed = start.elapsed();
    assert!(elapsed >= CALL_LIMIT, "Jira had its time: {elapsed:?}");
    let slack = Duration::from_secs(1);
    assert!(elapsed <= LONGEST_CLOSE + slack, "{elapsed:?}");
    // Nothing is left that the end of the runtime has to wait for.
    sleep(BLOCKING_LIMIT / 10).await;
    assert!(!engine.lock().store.is_in_use());
    let (result, _) = outcome(&mut client, 1).await;
    assert!(matches!(result, ActionOutcome::Failed(_)), "{result:?}");
}
