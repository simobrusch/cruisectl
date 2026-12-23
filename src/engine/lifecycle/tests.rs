use std::sync::mpsc;
use std::thread;

use tempfile::TempDir;

use super::*;
use crate::engine::lock::{holder, wait_until_free};
use crate::secrets::SecretStore;
use crate::secrets::tests::Locked;

/// Notes whether the lock was still held when it went away.
struct Witness {
    lock: PathBuf,
    held: mpsc::Sender<bool>,
}

impl Drop for Witness {
    fn drop(&mut self) {
        let holder = holder(&self.lock).expect("should look");
        self.held.send(holder.is_some()).expect("send");
    }
}

#[test]
fn the_lock_outlives_tasks_that_did_not_end() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    let (held, was_held) = mpsc::channel();
    let witness = Witness {
        lock: path.clone(),
        held,
    };

    let stuck = async |_: &Lock| {
        tokio::spawn(async move {
            let _witness = witness;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        Ok(())
    };
    run_holding(lock, BLOCKING_LIMIT, stuck).expect("should end");

    assert_eq!(was_held.recv(), Ok(true));
    wait_until_free(&path);
}

#[test]
fn a_keyring_that_hangs_does_not_stop_the_engine() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    // The owner is not there.
    let (keyring, _asked, unlock) = Locked::new();
    let (ended, has_ended) = mpsc::channel();

    thread::spawn(move || {
        let asking = async |_: &Lock| {
            tokio::task::spawn_blocking(move || keyring.get(Service::Jira));
            tokio::task::yield_now().await;
            Ok(())
        };
        let result = run_holding(lock, Duration::from_millis(50), asking);
        ended.send(result.is_ok()).expect("send");
    });

    assert_eq!(has_ended.recv_timeout(Duration::from_secs(5)), Ok(true));
    let holder = holder(&path).expect("should look");
    assert!(holder.is_some(), "the call still runs");
    drop(unlock);
}

#[test]
fn a_disk_that_hangs_does_not_stop_the_end() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");
    let (release, released) = mpsc::channel::<()>();
    let (ended, has_ended) = mpsc::channel();

    thread::spawn(move || {
        let saving = async |_: &Lock| {
            tokio::task::spawn_blocking(move || released.recv());
            tokio::task::yield_now().await;
            Ok(())
        };
        let result = run_holding(lock, Duration::from_millis(50), saving);
        // Nobody listens any more if it took too long.
        let _ = ended.send(result.is_ok());
    });

    assert_eq!(has_ended.recv_timeout(Duration::from_secs(5)), Ok(true));
    let holder = holder(&path).expect("should look");
    assert!(holder.is_some(), "the disk may still change the database");
    drop(release);
}

#[test]
fn the_lock_is_free_if_a_slow_disk_ends_in_time() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("engine.lock");
    let lock = Lock::take(&path).expect("should try").expect("free");

    let saving = async |_: &Lock| {
        tokio::task::spawn_blocking(|| thread::sleep(Duration::from_millis(50)));
        tokio::task::yield_now().await;
        Ok(())
    };
    run_holding(lock, BLOCKING_LIMIT, saving).expect("should end");

    wait_until_free(&path);
}

#[test]
fn deleting_a_missing_database_is_fine() {
    let folder = TempDir::new().expect("temp dir");
    let database = folder.path().join("cruisectl.db");
    delete_database(&database).expect("nothing to delete");
    fs::write(&database, "old").expect("write");
    fs::write(folder.path().join("cruisectl.db-wal"), "old").expect("write");

    delete_database(&database).expect("should delete");

    assert_eq!(fs::read_dir(folder.path()).expect("list").count(), 0);
}
