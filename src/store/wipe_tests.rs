//! What is left of a board in the files after it was deleted.

use std::fs;
use std::path::Path;

use super::tests::{entry, meta, story, temp_store};
use super::*;
use crate::domain::Story;

pub const TITLE: &str = "A title that nobody else may read";

/// Whether any file in the folder has this text.
pub fn files_hold(folder: &Path, text: &str) -> bool {
    let files = fs::read_dir(folder).expect("list");
    files.map(|file| file.expect("entry").path()).any(|file| {
        let bytes = fs::read(&file).unwrap_or_default();
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

/// Enough for several pages, also of the kind for long texts.
fn board() -> Vec<Story> {
    let story = |number: usize| Story {
        title: TITLE.into(),
        description: TITLE.repeat(number),
        ..story(&format!("PAY-{number}"))
    };
    (1..200).map(story).collect()
}

#[test]
fn nothing_of_a_deleted_board_stays_in_the_files() {
    let (dir, mut store) = temp_store();
    store.append_log(&entry("moved")).expect("log");
    store.save_board(&meta(), &[], &board()).expect("save");
    store.save_board(&meta(), &[], &board()[..9]).expect("save");
    assert!(files_hold(dir.path(), TITLE));

    store.forget_board(Copies::Delete).expect("forget");

    assert!(!files_hold(dir.path(), TITLE), "while the store is open");
    assert_eq!(store.recent_log(9).expect("log").items.len(), 1);
    drop(store);
    assert!(!files_hold(dir.path(), TITLE));
}

#[test]
fn the_copies_from_before_an_upgrade_go_as_well() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    for version in 2..MIGRATIONS.len() {
        let mut store = Store::open_with(&path, &MIGRATIONS[..version]).expect("open");
        store.replace(&board()).expect("save");
    }
    let mut store = Store::open(&path).expect("upgrade");
    fs::write(suffixed(&path, ".before-v3.partial"), TITLE).expect("write");
    assert!(files_hold(dir.path(), TITLE));

    store.forget_board(Copies::Delete).expect("forget");

    assert!(!files_hold(dir.path(), TITLE));
}

/// Another program can still read what was there when it began.
#[test]
fn with_a_reader_the_rest_goes_at_the_next_save() {
    let (dir, mut store) = temp_store();
    store.save_board(&meta(), &[], &board()).expect("save");
    let reader = Connection::open(dir.path().join("data.db")).expect("open");
    let sql = "BEGIN; SELECT count(*) FROM cache";
    reader.execute_batch(sql).expect("read");

    store.forget_board(Copies::Delete).expect("forget");

    assert!(files_hold(dir.path(), TITLE), "the reader needs it");
    drop(reader);
    store.save_board(&meta(), &[], &[]).expect("save");
    assert!(!files_hold(dir.path(), TITLE));
}

#[test]
fn a_board_that_could_not_be_deleted_goes_at_the_next_save() {
    let (dir, mut store) = temp_store();
    store.save_board(&meta(), &[], &board()).expect("save");
    let writer = Connection::open(dir.path().join("data.db")).expect("open");
    writer.execute_batch("BEGIN IMMEDIATE").expect("lock");

    let error = store
        .forget_board(Copies::Delete)
        .expect_err("it is locked");

    assert!(error.is_locked(), "{error}");
    drop(writer);
    store.save_board(&meta(), &[], &[]).expect("save");
    assert!(!files_hold(dir.path(), TITLE));
}

/// Such as after the engine was killed.
#[test]
fn the_next_start_cleans_up_what_is_left() {
    let (dir, mut store) = temp_store();
    store.save_board(&meta(), &[], &board()).expect("save");
    let path = dir.path().join("data.db");
    let reader = Connection::open(&path).expect("open");
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM cache")
        .expect("read");
    store.forget_board(Copies::Delete).expect("forget");
    // Without a last look at the files, as if it had been killed.
    std::mem::forget(store);
    drop(reader);
    assert!(files_hold(dir.path(), TITLE));

    let _store = Store::open(&path).expect("open");

    assert!(!files_hold(dir.path(), TITLE));
}

/// Another migration that empties the cache, as a later version might add it.
pub fn open_next(path: &Path) -> Store {
    let next = "DELETE FROM cache WHERE kind <> 'account'";
    Store::open_with(path, &[MIGRATIONS, &[next]].concat()).expect("upgrade")
}

/// A database from before the board had an account.
pub fn save_without_account(path: &Path) {
    let mut old = Store::open_with(path, &MIGRATIONS[..3]).expect("open");
    old.replace(&board()).expect("save");
    old.append_log(&entry("moved")).expect("log");
}

/// Only an older version can still need it.
#[test]
fn of_a_copy_only_the_board_can_go() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    save_without_account(&path);
    fs::write(suffixed(&path, ".before-v2"), "no database".repeat(200)).expect("write");
    let mut store = Store::open(&path).expect("upgrade");

    store.forget_board(Copies::KeepLog).expect("forget");

    assert!(!files_hold(dir.path(), TITLE));
    assert!(!suffixed(&path, ".before-v2").exists(), "it helps nobody");
    let copy = suffixed(&path, &format!(".before-v{}", MIGRATIONS.len()));
    let old = Store::open_with(&copy, &MIGRATIONS[..3]).expect("open the copy");
    assert_eq!(old.recent_log(9).expect("log").items, [entry("moved")]);
}

/// Otherwise nobody knows whose data the next upgrade leaves.
#[test]
fn every_later_migration_keeps_the_account() {
    for sql in &MIGRATIONS[4..] {
        let empties = sql.contains("DELETE FROM cache");
        let keeps = ["kind <> 'account'", "kind = 'session'", "kind = 'run'"];
        assert!(!empties || keeps.iter().any(|x| sql.contains(x)), "{sql}");
    }
}

#[test]
fn nothing_that_github_told_stays_in_the_files() {
    let (dir, mut store) = temp_store();
    let pr = crate::domain::Pr {
        title: TITLE.into(),
        ..crate::domain::samples::pr()
    };
    store.replace(&[pr]).expect("save");
    assert!(files_hold(dir.path(), TITLE));

    store.forget_github().expect("forget");

    assert!(!files_hold(dir.path(), TITLE), "while the store is open");
}
