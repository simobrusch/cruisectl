//! Tests of upgrading the database and of the copy made before it.

use std::fs;
use std::path::Path;
use std::time::Duration;

use super::tests::{entry, mode, open_version_one, stories, story, version_one};
use super::works::tests::{notes, saved_ready, saved_works, step_lines};
use super::*;
use crate::domain::{Answered, RemarkId, samples};

/// Another migration, as a later version might add it.
const NEXT: &str = "CREATE TABLE extra (id INTEGER)";

#[test]
fn migration_keeps_data() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let longer = [MIGRATIONS[0], NEXT];

    let store = Store::open_with(&path, &longer).expect("upgrade");

    assert_eq!(stories(&store), [story("PAY-1")]);
    store
        .conn
        .execute("INSERT INTO extra VALUES (1)", [])
        .expect("new table");
    let backup = dir.path().join("data.db.before-v2");
    assert_eq!(mode(&backup), 0o600);
    let old = open_version_one(&backup).expect("the copy is still version 1");
    assert_eq!(stories(&old), [story("PAY-1")]);
}

/// The stories of version 1 had no status, but the log stays readable.
#[test]
fn version_two_empties_the_cache_but_not_the_log() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let mut store = open_version_one(&path).expect("open");
    store.append_log(&entry("moved")).expect("log");
    drop(store);

    let store = Store::open(&path).expect("upgrade");

    assert!(stories(&store).is_empty());
    assert_eq!(store.recent_log(5).expect("log").items, [entry("moved")]);
}

/// Nobody else has them, so nothing could bring them back.
#[test]
fn links_drafts_and_works_survive_the_migration() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let link = PrLink {
        pr: samples::pr_id(),
        story: None,
    };
    let answer = RemarkAnswer {
        pr: samples::pr_id(),
        remark: RemarkId("IC_1".into()),
        answer: Answered::Seen,
        at: samples::at(5),
        edited: None,
    };
    let draft = samples::review_draft();
    let mut store = Store::open(&path).expect("open");
    store.replace(&[story("PAY-1")]).expect("stories");
    store.save_link(&link).expect("link");
    store.save_answer(&answer).expect("answer");
    store.save_draft(&draft).expect("draft");
    let work = saved_works().remove(0);
    let (id, lines) = (work.work.id, step_lines());
    let finding = (NoteKind::Finding, notes().remove(0));
    let notes = [finding.clone()];
    store.save_work_with(&work, &lines, &notes).expect("work");
    let ready = saved_ready().remove(0);
    store.save_ready(&ready).expect("ready");
    store.save_queue(&[id]).expect("queue");
    // A logout is about Jira.
    store.forget_board(Copies::Delete).expect("forget");
    store.replace(&[story("PAY-1")]).expect("stories");
    drop(store);

    let next = [MIGRATIONS, &["DELETE FROM cache WHERE kind <> 'account'"]].concat();
    let store = Store::open_with(&path, &next).expect("upgrade");

    assert_eq!(stories(&store), []);
    assert_eq!(store.links().expect("links").items, [link]);
    assert_eq!(store.answers().expect("answers").items, [answer]);
    assert_eq!(store.drafts().expect("drafts").items, [draft]);
    assert_eq!(store.works().expect("works").items, [work]);
    assert_eq!(store.work_steps(id).expect("steps").items, lines);
    let findings = store.notes(NoteKind::Finding, id).expect("notes");
    assert_eq!(findings.items, [finding.1]);
    assert_eq!(store.ready_records().expect("ready").items, [ready]);
    assert_eq!(store.queue().expect("queue").items, [id]);
}

#[test]
fn no_copy_is_made_without_an_upgrade() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");

    version_one(&path);
    version_one(&path);

    let names: Vec<_> = fs::read_dir(dir.path())
        .expect("list")
        .map(|file| file.expect("entry").file_name())
        .collect();
    assert_eq!(names, ["data.db"]);
}

#[test]
fn a_failed_migration_keeps_the_old_database() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let broken = [MIGRATIONS[0], NEXT, "NOT SQL"];

    let result = Store::open_with(&path, &broken);

    let error = result.expect_err("broken migration");
    assert!(matches!(error, StoreError::Migration { .. }), "{error}");
    assert!(error.to_string().contains("data.db"), "{error}");
    let store = open_version_one(&path).expect("still version 1");
    assert_eq!(stories(&store), [story("PAY-1")]);
}

#[test]
fn newer_database_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let newer = [MIGRATIONS, &[NEXT]].concat();
    drop(Store::open_with(&path, &newer).expect("newer"));
    let before = fs::read(&path).expect("read");

    let error = Store::open(&path).expect_err("too new");

    assert_eq!(
        error.to_string(),
        "This database was made by a newer cruisectl. Please update."
    );
    assert_eq!(fs::read(&path).expect("read"), before);
}

#[test]
fn a_half_written_copy_does_not_block_the_upgrade() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let leftover = dir.path().join("data.db.before-v2.partial");
    fs::write(&leftover, "half a copy, not a database".repeat(200)).expect("write");

    let store = Store::open_with(&path, &[MIGRATIONS[0], NEXT]).expect("upgrade");

    assert_eq!(stories(&store), [story("PAY-1")]);
    assert!(!leftover.exists());
}

/// No file of an unfinished copy, including its WAL files.
fn assert_no_partial(dir: &Path) {
    for file in fs::read_dir(dir).expect("list") {
        let name = file.expect("entry").file_name();
        assert!(!name.to_string_lossy().contains(".partial"), "{name:?}");
    }
}

#[test]
fn a_later_upgrade_copies_the_current_data() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    Store::open_with(&path, &[MIGRATIONS[0], "NOT SQL"]).expect_err("broken upgrade");
    let mut store = open_version_one(&path).expect("still version 1");
    store.replace(&[story("PAY-2")]).expect("more work");
    drop(store);

    drop(Store::open_with(&path, &[MIGRATIONS[0], NEXT]).expect("upgrade"));

    assert_no_partial(dir.path());
    let copy = open_version_one(&dir.path().join("data.db.before-v2")).expect("open the copy");
    assert_eq!(stories(&copy), [story("PAY-2")]);
}

#[test]
fn a_copy_that_does_not_hold_the_old_version_is_replaced() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let backup = dir.path().join("data.db.before-v2");
    version_one(&path);
    fs::write(&backup, "not a database".repeat(200)).expect("write");

    drop(Store::open_with(&path, &[MIGRATIONS[0], NEXT]).expect("upgrade"));

    let copy = open_version_one(&backup).expect("open the copy");
    assert_eq!(stories(&copy), [story("PAY-1")]);
}

#[test]
fn the_copy_holds_rows_that_are_only_in_the_wal_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let mut writer = open_version_one(&path).expect("open");
    writer
        .conn
        .execute_batch("PRAGMA wal_autocheckpoint = 0")
        .expect("no checkpoint");
    writer.replace(&[story("PAY-2")]).expect("save");
    let main_file_only = dir.path().join("main-file-only.db");
    fs::copy(&path, &main_file_only).expect("copy");
    let without_wal = open_version_one(&main_file_only).expect("open");
    assert_eq!(stories(&without_wal), [story("PAY-1")]);

    drop(Store::open_with(&path, &[MIGRATIONS[0], NEXT]).expect("upgrade"));

    let copy = open_version_one(&dir.path().join("data.db.before-v2")).expect("open");
    assert_eq!(stories(&copy), [story("PAY-2")]);
}

#[test]
fn upgraded_data_does_not_replace_a_good_copy() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let copy = dir.path().join("data.db.before-v2");
    version_one(&path);
    fs::copy(&path, &copy).expect("a good copy");
    let good = fs::read(&copy).expect("read");
    // Another process upgraded after this one had read version 1.
    let upgraded = Store::open_with(&path, &[MIGRATIONS[0], NEXT]).expect("upgrade");
    fs::write(&copy, &good).expect("restore the good copy");

    back_up(&upgraded.conn, &copy, 1).expect("discard the new copy");

    assert_eq!(fs::read(&copy).expect("read"), good);
    assert_no_partial(dir.path());
}

#[test]
fn a_failed_backup_leaves_no_partial_copy() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("source.db");
    // Without WAL, an exclusive lock also stops the reader that copies.
    let source = Connection::open(&path).expect("open");
    source.execute_batch("CREATE TABLE t (x)").expect("table");
    source.busy_timeout(Duration::ZERO).expect("no waiting");
    let other = Connection::open(&path).expect("open again");
    other.execute_batch("BEGIN EXCLUSIVE").expect("lock");

    let error = back_up(&source, &dir.path().join("copy"), 0).expect_err("locked");

    assert!(matches!(error, StoreError::Database(_)), "{error}");
    assert_no_partial(dir.path());
}

#[test]
fn a_copy_that_cannot_be_renamed_is_removed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    let target = dir.path().join("data.db.before-v2");
    fs::create_dir(&target).expect("a folder in the way");
    let store = open_version_one(&path).expect("open");

    let error = back_up(&store.conn, &target, 1).expect_err("cannot rename");

    assert!(matches!(error, StoreError::File { .. }), "{error}");
    assert_no_partial(dir.path());
}
