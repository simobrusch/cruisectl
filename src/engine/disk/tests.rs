use std::sync::mpsc::{Receiver, channel};

use uuid::Uuid;

use super::*;
use crate::domain::Stage;
use crate::domain::samples::log;

fn temp_disk() -> (tempfile::TempDir, Disk) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open(&dir.path().join("data.db")).expect("open");
    (dir, Disk::new(store))
}

/// Notes its name when it is saved.
fn add_board(disk: &Disk, name: &'static str) -> Receiver<&'static str> {
    let (note, noted) = channel();
    disk.save(Source::SavedBoard, "the board", move |_| {
        note.send(name).expect("send");
        Ok(())
    });
    noted
}

#[test]
fn a_newer_board_takes_the_place_of_one_that_waits() {
    let (_dir, disk) = temp_disk();
    let old = add_board(&disk, "old");
    let new = add_board(&disk, "new");

    assert_eq!(disk.save_waiting().len(), 1);

    assert!(old.try_recv().is_err());
    assert_eq!(new.try_recv(), Ok("new"));
}

#[test]
fn a_newer_board_is_saved_after_the_one_that_is_just_saved() {
    let (_dir, disk) = temp_disk();
    let (note, noted) = channel();
    let again = disk.clone();
    disk.save(Source::SavedBoard, "the board", move |_| {
        let note = note.clone();
        again.save(Source::SavedBoard, "the board", move |_| {
            note.send(()).expect("send");
            Ok(())
        });
        Ok(())
    });

    assert_eq!(disk.save_waiting().len(), 2);

    assert_eq!(noted.try_recv(), Ok(()));
}

#[test]
fn one_saver_works_at_a_time() {
    let (_dir, disk) = temp_disk();
    assert!(!disk.begin(), "nothing waits");
    let _old = add_board(&disk, "old");

    assert!(disk.begin());
    assert!(!disk.begin());
    assert!(!disk.end(), "the board still waits");
    disk.save_waiting();
    assert!(disk.end());

    let _new = add_board(&disk, "new");
    assert!(disk.begin());
}

/// All wait behind the first one, so the order would be wrong otherwise.
#[test]
fn if_the_log_fails_no_action_may_be_sent_and_no_result_is_lost() {
    let (dir, disk) = temp_disk();
    let id = Some(Uuid::from_u128(1));
    let sent = LogEntry {
        id,
        stage: Stage::Sent,
        ..log()[0].clone()
    };
    let result = LogEntry {
        id,
        ..log()[0].clone()
    };
    let breaker = rusqlite::Connection::open(dir.path().join("data.db")).expect("open");
    let rename = |from: &str, to: &str| {
        let sql = format!("ALTER TABLE {from} RENAME TO {to}");
        breaker.execute_batch(&sql).expect("rename");
    };
    rename("action_log", "gone");
    disk.add_entry(log()[1].clone());
    let mut saved = disk.add_sent(sent);
    disk.add_entry(result);

    let reports = disk.save_waiting();

    assert_eq!(reports.len(), 1, "one try for all");
    assert!(reports[0].saved.is_err());
    assert!(matches!(saved.try_recv(), Ok(Err(_))));
    rename("gone", "action_log");
    assert!(disk.save_waiting().is_empty(), "it needs a reason");
    disk.retry_log();
    disk.save_waiting();
    let entries = disk.recent_log(9).expect("log").items;
    assert_eq!(entries, [log()[0].clone(), log()[1].clone()]);
    assert!(disk.close().is_empty());
}
