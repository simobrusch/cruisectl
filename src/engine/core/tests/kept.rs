//! What of the old board is still on the disk at the next start, and what of the
//! copies that upgrades left.

use rusqlite::Connection;

use super::login::{NOT_IN_A_PULL_REQUEST, Two, assert_empty};
use super::*;
use crate::store::wipe_tests::{TITLE, files_hold, open_next, save_without_account};

/// What a start shows, and what it leaves on the disk.
async fn assert_all_goes_at_the_next_start(two: &Two, title: &str) {
    let folder = two.t.dir.path();
    assert!(files_hold(folder, title), "it could not be deleted");
    let again = two.restart();
    assert_empty(&again.subscribe().borrow());
    again.saved().await;
    assert!(!files_hold(folder, title));

    again.sync().await;
    again.saved().await;
    let third = two.restart();
    assert_eq!(third.subscribe().borrow().stories.len(), 14, "only once");
}

/// Another program has locked the database until after the end.
#[tokio::test]
async fn a_board_in_a_locked_database_goes_at_the_next_start() {
    let two = Two::new().await;
    let title = two.t.story(NOT_IN_A_PULL_REQUEST).title;
    let other = Connection::open(database(&two.t.dir)).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");

    two.t.engine.logged_out(Service::Jira);
    two.t.engine.give_up_running();
    two.t.engine.save_rest(Duration::from_millis(100)).await;
    let disk = two.t.engine.lock().store.clone();
    disk.until_idle().await;
    drop(other);

    assert_all_goes_at_the_next_start(&two, &title).await;
}

/// The end comes before the disk was even asked.
#[tokio::test(start_paused = true)]
async fn a_board_on_a_slow_disk_goes_at_the_next_start() {
    let two = Two::new().await;
    let title = two.t.story(NOT_IN_A_PULL_REQUEST).title;
    two.t.engine.lock().store.be_slow(Duration::from_secs(60));

    two.t.engine.logged_out(Service::Jira);
    two.t.engine.give_up_running();
    two.t.engine.save_rest(Duration::from_secs(2)).await;

    assert_all_goes_at_the_next_start(&two, &title).await;
}

#[tokio::test(start_paused = true)]
async fn an_upgrade_keeps_its_copy_until_the_account_changes() {
    for is_logout in [true, false] {
        let two = Two::new().await;
        let title = two.t.story(NOT_IN_A_PULL_REQUEST).title;
        let folder = two.t.dir.path();
        let store = open_next(&database(&two.t.dir));
        let ports = two.switch.ports();
        let engine = Engine::with_pause(ports, store, false, Duration::ZERO);
        engine.saved().await;
        let copy = folder.join("data.db.before-v11");
        assert!(copy.exists() && files_hold(folder, &title));
        assert!(engine.subscribe().borrow().stories.is_empty());

        if is_logout {
            engine.logged_out(Service::Jira);
        } else {
            two.change();
            engine.login_changed(Service::Jira);
        }
        engine.saved().await;

        assert!(!copy.exists() && !files_hold(folder, &title));
    }
}

/// Nobody knows whose board it was, but an older version can still need the log.
#[tokio::test(start_paused = true)]
async fn the_first_start_with_accounts_keeps_the_copy_without_its_board() {
    let two = Two::new().await;
    let dir = tempfile::tempdir().expect("temp dir");
    save_without_account(&database(&dir));
    assert!(files_hold(dir.path(), TITLE));
    let ports = two.switch.ports();

    let engine = Engine::with_pause(ports, open_store(&dir), false, Duration::ZERO);
    engine.saved().await;

    assert!(!files_hold(dir.path(), TITLE));
    let copy = dir.path().join("data.db.before-v10");
    assert!(copy.exists());

    engine.logged_out(Service::Jira);
    engine.saved().await;
    assert!(!copy.exists());
}
