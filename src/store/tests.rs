//! Tests of opening, and made-up data for all store tests.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use jiff::Timestamp;
use tempfile::TempDir;
use uuid::Uuid;

use super::*;
use crate::domain::*;

pub fn temp_store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open(&dir.path().join("data.db")).expect("open");
    (dir, store)
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("valid timestamp")
}

fn lena() -> Person {
    Person {
        id: "lena".into(),
        name: "Lena".into(),
    }
}

pub fn story(key: &str) -> Story {
    Story {
        id: IssueId(key.into()),
        key: StoryKey(key.into()),
        title: "Pay by card".into(),
        kind: "Story".into(),
        status: samples::status("To Do"),
        epic: None,
        sub_task_of: None,
        assignee: Some(lena()),
        points: Some(3.0),
        sprint: Some(1),
        rank: 1,
        description: "A card form".into(),
        criteria: vec!["It takes cards".into()],
        comments: Vec::new(),
        readiness: Readiness::Ready,
    }
}

pub fn meta() -> Meta {
    Meta {
        columns: samples::columns(&["To Do", "Done"]),
        me: lena(),
        board: BoardKind::ColumnsAndBacklog,
        synced_at: Some(at(9)),
        account: Some(samples::account()),
    }
}

pub fn entry(what: &str) -> LogEntry {
    LogEntry {
        at: at(5),
        actor: Actor::Agent("claude".into()),
        what: what.into(),
        target: Some("PAY-1".into()),
        result: "ok".into(),
        id: None,
        stage: Stage::Finished,
        site: None,
    }
}

fn pr() -> Pr {
    Pr {
        id: PrId {
            repo: "shop/pay".into(),
            number: 7,
        },
        story: None,
        title: "Add card form".into(),
        branch: "feat/card".into(),
        author: lena(),
        draft: false,
        merged: false,
        reviewers: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        updated: at(1),
    }
}

fn run() -> Run {
    Run {
        id: 41,
        repo: "shop/pay".into(),
        workflow: "deploy".into(),
        branch: "main".into(),
        pr: Some(pr().id),
        state: RunState::Failed,
        jobs: Vec::new(),
        at: at(2),
        log_excerpt: "one test failed".into(),
    }
}

fn session() -> Session {
    Session {
        id: Uuid::new_v4(),
        account: None,
        story: StoryKey("PAY-1".into()),
        repo: "shop/pay".into(),
        agent: "claude".into(),
        state: SessionState::Waiting(Why::asks("Which form?")),
        since: at(3),
        output: String::new(),
        notes: Vec::new(),
        can_resume: false,
    }
}

fn sprint() -> Sprint {
    Sprint {
        id: 1,
        name: "Sprint 1".into(),
        goal: "Cards".into(),
        ends: Some(jiff::civil::date(2026, 12, 31)),
        active: true,
    }
}

pub fn mode(path: &Path) -> u32 {
    let metadata = fs::metadata(path).expect("file exists");
    metadata.permissions().mode() & 0o777
}

pub fn stories(store: &Store) -> Vec<Story> {
    store.load().expect("load").items
}

/// Opens the database with the first migration only.
pub fn open_version_one(path: &Path) -> Result<Store, StoreError> {
    Store::open_with(path, &MIGRATIONS[..1])
}

/// A closed database of version 1 with one story in it.
pub fn version_one(path: &Path) {
    let mut store = open_version_one(path).expect("open");
    store.replace(&[story("PAY-1")]).expect("save");
}

#[test]
fn data_survives_reopen() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let session = session();
    {
        let mut store = Store::open(&path).expect("open");
        store.replace(&[story("PAY-1")]).expect("stories");
        store.replace(&[pr()]).expect("prs");
        store.replace(&[run()]).expect("runs");
        store
            .replace(std::slice::from_ref(&session))
            .expect("sessions");
        store.replace(&[sprint()]).expect("sprints");
        store.save_meta(&meta()).expect("meta");
        store.append_log(&entry("moved")).expect("log");
    }

    let store = Store::open(&path).expect("reopen");

    assert_eq!(stories(&store), [story("PAY-1")]);
    assert_eq!(store.load::<Pr>().expect("prs").items, [pr()]);
    assert_eq!(store.load::<Run>().expect("runs").items, [run()]);
    assert_eq!(store.load::<Session>().expect("sessions").items, [session]);
    assert_eq!(store.load::<Sprint>().expect("sprints").items, [sprint()]);
    assert_eq!(store.load_meta().expect("meta"), Some(meta()));
    assert_eq!(store.recent_log(5).expect("log").items, [entry("moved")]);
}

#[test]
fn only_the_owner_can_read_the_database_files() {
    let (dir, mut store) = temp_store();
    store.replace(&[story("PAY-1")]).expect("save");

    for name in ["data.db", "data.db-wal", "data.db-shm"] {
        assert_eq!(mode(&dir.path().join(name)), 0o600, "{name}");
    }
}

#[test]
fn open_closes_the_permissions_of_an_existing_database() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    version_one(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod");

    let _store = Store::open(&path).expect("open");

    assert_eq!(mode(&path), 0o600);
}

#[test]
fn errors_say_which_file_could_not_be_opened() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("missing").join("data.db");

    let error = Store::open(&path).expect_err("no folder");

    assert!(error.to_string().contains("missing/data.db"), "{error}");
}

#[test]
fn a_damaged_or_foreign_file_is_named_and_left_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("data.db");
    let content = "shopping list".repeat(200);
    fs::write(&path, &content).expect("write");

    let error = Store::open(&path).expect_err("not a database");

    assert_eq!(
        error.to_string(),
        format!(
            "{} is damaged or is not a cruisectl database. Move it away and start cruisectl again.",
            path.display()
        )
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), content);
}

#[test]
fn other_errors_while_opening_name_the_file() {
    let busy = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(5), None);

    let error = StoreError::from(busy).while_opening(Path::new("/data/data.db"));

    assert!(matches!(error, StoreError::Open { .. }), "{error}");
    assert!(
        error
            .to_string()
            .starts_with("Could not open the database /data/data.db: "),
        "{error}"
    );
}

/// Only then does an entry of the action log survive a power cut.
#[test]
fn a_write_is_on_the_disk_once_it_is_done() {
    let (_dir, store) = temp_store();

    let sync = store
        .conn
        .query_row("PRAGMA synchronous", [], |row| row.get::<_, i64>(0));

    let full = 2;
    assert_eq!(sync.expect("read"), full);
}
