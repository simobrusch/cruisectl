//! Entries that belong together, and builds that do not know of that.

use uuid::Uuid;

use super::tests::{entry, stories, story, temp_store};
use super::*;
use crate::domain::{LogEntry, Stage};

fn part(id: u128, stage: Stage) -> LogEntry {
    LogEntry {
        id: Some(Uuid::from_u128(id)),
        stage,
        ..entry("move")
    }
}

#[test]
fn a_late_result_does_not_come_before_newer_actions() {
    let (_dir, mut store) = temp_store();
    store.append_log(&part(1, Stage::Sent)).expect("append");
    for _ in 0..5 {
        store.append_log(&entry("newer")).expect("append");
    }
    store.append_log(&part(1, Stage::Finished)).expect("append");

    let two = store.recent_log(2).expect("log").items;
    let all = store.recent_log(9).expect("log").items;

    assert_eq!(two, vec![entry("newer"); 2]);
    assert_eq!(all.len(), 6);
    assert_eq!(all[5], part(1, Stage::Finished));
}

fn result(id: u128, result: &str) -> LogEntry {
    LogEntry {
        result: result.into(),
        ..part(id, Stage::Finished)
    }
}

/// An old engine can still save the true result after the next one gave it up.
#[test]
fn an_action_with_two_results_has_one_line_with_the_true_one() {
    let unknown = result(1, LogEntry::UNKNOWN);
    for results in [
        [unknown.clone(), result(1, "ok")],
        [result(1, "ok"), unknown.clone()],
    ] {
        let (_dir, mut store) = temp_store();
        store.append_log(&part(1, Stage::Sent)).expect("append");
        for entry in &results {
            store.append_log(entry).expect("append");
            store.append_log(&self::entry("other")).expect("append");
        }

        let log = store.recent_log(9).expect("log").items;

        assert_eq!(log, [entry("other"), entry("other"), result(1, "ok")]);
    }
}

#[test]
fn the_newest_of_two_true_results_counts() {
    let (_dir, mut store) = temp_store();
    store.append_log(&part(1, Stage::Sent)).expect("append");
    for text in ["first", "second"] {
        store.append_log(&result(1, text)).expect("append");
    }

    let log = store.recent_log(9).expect("log").items;

    assert_eq!(log, [result(1, "second")]);
}

#[test]
fn a_result_from_before_the_line_is_complete_does_not_add_a_line() {
    let (_dir, mut store) = temp_store();
    store.append_log(&result(1, "ok")).expect("append");
    store.append_log(&part(1, Stage::Sent)).expect("append");
    let unknown = result(1, LogEntry::UNKNOWN);
    store.append_log(&unknown).expect("append");

    let log = store.recent_log(9).expect("log").items;

    assert_eq!(log, [result(1, "ok")]);
}

#[test]
fn open_entries_are_found_however_old() {
    let (_dir, mut store) = temp_store();
    let damaged = "INSERT INTO action_log (entry) VALUES ('hidden'), (x'00'), ('{}')";
    store.conn.execute(damaged, []).expect("insert garbage");
    for id in 1..=3 {
        store.append_log(&part(id, Stage::Sent)).expect("append");
    }
    store.append_log(&part(2, Stage::Finished)).expect("append");
    for _ in 0..500 {
        store.append_log(&entry("newer")).expect("append");
    }

    let open = store.open_log().expect("log");

    assert_eq!(open, [part(1, Stage::Sent), part(3, Stage::Sent)]);
}

/// It would show two lines for each action.
#[test]
fn a_build_without_stages_refuses_the_database() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let mut store = Store::open_with(&path, &MIGRATIONS[..2]).expect("version 2");
    store.replace(&[story("PAY-1")]).expect("save");
    store.append_log(&entry("moved")).expect("log");
    drop(store);

    let store = Store::open_with(&path, &MIGRATIONS[..3]).expect("upgrade");

    assert_eq!(stories(&store), [story("PAY-1")], "the board stays");
    assert_eq!(store.recent_log(5).expect("log").items, [entry("moved")]);
    drop(store);
    let error = Store::open_with(&path, &MIGRATIONS[..2]).expect_err("too new");
    assert!(matches!(error, StoreError::Newer), "{error}");
}
