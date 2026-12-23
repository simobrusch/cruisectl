use std::sync::atomic::{AtomicUsize, Ordering};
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
    add(disk, Source::SavedBoard, name)
}

fn add(disk: &Disk, source: Source, name: &'static str) -> Receiver<&'static str> {
    let (note, noted) = channel();
    disk.save(source, name, move |_| {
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

/// The age is newer than the one that the board brings.
#[test]
fn an_age_waits_behind_a_board() {
    let (_dir, disk) = temp_disk();
    let board = add_board(&disk, "board");
    let age = add(&disk, Source::SavedAge, "age");

    let reports = disk.save_waiting();

    let order: Vec<Source> = reports.iter().map(|report| report.source).collect();
    assert_eq!(order, [Source::SavedBoard, Source::SavedAge]);
    assert_eq!((board.try_recv(), age.try_recv()), (Ok("board"), Ok("age")));
}

/// Saved after the board, the older age would replace the newer one.
#[test]
fn a_newer_board_takes_the_place_of_an_age_that_waits() {
    let (_dir, disk) = temp_disk();
    let age = add(&disk, Source::SavedAge, "age");
    let board = add_board(&disk, "board");

    assert_eq!(disk.save_waiting().len(), 1);

    assert!(age.try_recv().is_err());
    assert_eq!(board.try_recv(), Ok("board"));
}

#[test]
fn a_board_makes_up_for_an_age_that_could_not_be_saved() {
    let (_dir, disk) = temp_disk();
    let fails = |_: &mut Store| Err(StoreError::Newer);
    disk.save(Source::SavedAge, "age", fails);
    disk.save_waiting();
    let _board = add_board(&disk, "board");

    disk.save_waiting();

    assert!(disk.close().is_empty());
}

#[test]
fn the_disk_lacks_a_board_until_it_is_saved() {
    let (_dir, disk) = temp_disk();
    assert!(!disk.lacks(Source::SavedBoard));
    disk.save(Source::SavedBoard, "board", |_| Err(StoreError::Newer));
    assert!(disk.lacks(Source::SavedBoard), "it waits");
    disk.save_waiting();
    assert!(disk.lacks(Source::SavedBoard), "it failed");
    let again = disk.clone();
    disk.save(Source::SavedBoard, "board", move |_| {
        assert!(again.lacks(Source::SavedBoard), "it is on its way");
        Ok(())
    });

    disk.save_waiting();

    assert!(!disk.lacks(Source::SavedBoard));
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
    assert!(disk.begin().is_none(), "nothing waits");
    let _old = add_board(&disk, "old");

    let mut saving = disk.begin().expect("the board waits");
    assert!(disk.begin().is_none());
    assert!(!saving.end(), "the board still waits");
    disk.save_waiting();
    assert!(saving.end());

    let _new = add_board(&disk, "new");
    let _next = disk.begin().expect("the new board waits");
    drop(saving);
    assert!(disk.begin().is_none(), "the next one still works");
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

/// As if another program had locked the database.
fn locked() -> StoreError {
    let busy = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY);
    StoreError::Database(rusqlite::Error::SqliteFailure(busy, None))
}

#[test]
fn a_locked_board_lets_a_log_entry_go_first() {
    let (_dir, disk) = temp_disk();
    let (again, tries) = (disk.clone(), AtomicUsize::new(0));
    disk.save(Source::SavedBoard, "the board", move |_| {
        if tries.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(());
        }
        again.add_entry(log()[0].clone());
        Err(locked())
    });

    let reports = disk.save_waiting();

    let order: Vec<_> = reports.iter().map(|report| report.name).collect();
    assert_eq!(order, ["the action log", "the board"]);
    assert!(reports.iter().all(|report| report.saved.is_ok()));
    assert!(disk.close().is_empty());
}

#[test]
fn a_locked_board_does_not_come_back_if_there_is_a_newer_one() {
    let (_dir, disk) = temp_disk();
    let (again, tries) = (disk.clone(), Arc::new(AtomicUsize::new(0)));
    let old = tries.clone();
    let (note, noted) = channel();
    disk.save(Source::SavedBoard, "the board", move |_| {
        old.fetch_add(1, Ordering::SeqCst);
        let note = note.clone();
        again.save(Source::SavedBoard, "the board", move |_| {
            note.send("new").expect("send");
            Ok(())
        });
        again.add_entry(log()[0].clone());
        Err(locked())
    });

    disk.save_waiting();

    assert_eq!(noted.try_recv(), Ok("new"));
    assert_eq!(tries.load(Ordering::SeqCst), 1);
}

#[test]
fn a_saver_that_panics_makes_room_for_the_next_one() {
    let (_dir, disk) = temp_disk();
    let _board = add_board(&disk, "board");
    let saver = disk.clone();
    let saving = std::thread::spawn(move || {
        let _saving = saver.begin();
        panic!("the task of the saver panics on purpose");
    });
    assert!(saving.join().is_err());

    assert!(disk.begin().is_some());
}

/// The engine hears later that the entry was not saved, and may have ended the
/// action until then.
#[test]
fn a_late_result_of_an_action_that_was_not_sent_stands_alone() {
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
    let rename = |sql: &str| breaker.execute_batch(sql).expect("rename");
    rename("ALTER TABLE action_log RENAME TO gone");
    let _saved = disk.add_sent(sent);
    disk.save_waiting();

    disk.add_entry(result);

    rename("ALTER TABLE gone RENAME TO action_log");
    assert!(disk.save_waiting().is_empty(), "the disk gets some time");
    disk.retry_log();
    disk.save_waiting();
    disk.add_entry(log()[1].clone());
    disk.save_waiting();
    let entries = disk.recent_log(9).expect("log").items;
    assert_eq!(entries, [log()[1].clone(), log()[0].clone()]);
}

#[test]
fn a_locked_age_does_not_come_back_if_there_is_a_newer_board() {
    let (_dir, disk) = temp_disk();
    let (again, tries) = (disk.clone(), Arc::new(AtomicUsize::new(0)));
    let old = tries.clone();
    disk.save(Source::SavedAge, "the age of the board", move |_| {
        if old.fetch_add(1, Ordering::SeqCst) == 0 {
            again.save(Source::SavedBoard, "the board", |_| Ok(()));
            again.add_entry(log()[0].clone());
        }
        Err(locked())
    });

    disk.save_waiting();

    assert_eq!(tries.load(Ordering::SeqCst), 1);
    assert!(disk.close().is_empty());
}
