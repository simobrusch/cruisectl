//! `cruisectl logout`.

use std::fs;
use std::os::unix::net::UnixListener;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::Connection;
use tokio::net::UnixStream;

use super::super::super::background::runtime;
use super::super::super::background::tests::engine_of;
use super::*;
use crate::domain::samples::{account, alex, log, stories};
use crate::domain::{BoardKind, Story};
use crate::engine::lock::Lock;
use crate::protocol::{PROTOCOL, ToEngine, ToUi, read_frame, write_frame};
use crate::secrets::tests::MemoryStore;
use crate::store::wipe_tests::files_hold;
use crate::store::{Meta, Store, is_marked};

/// The engine may know a token that the keyring has lost.
#[test]
fn a_logout_always_reaches_the_engine() {
    for store in [MemoryStore::default(), MemoryStore::broken()] {
        let mut world = with_settings(JIRA);
        world.store = Arc::new(store);
        let engine = engine_of(&world, PROTOCOL, 0, Duration::ZERO);

        let outcome = world.run(&["logout", "jira"], "");

        let heard = engine.join().expect("engine");
        assert!(heard.is_some(), "{}", outcome.output);
    }
}

/// Otherwise the next start would show it.
#[test]
fn a_logout_without_an_engine_deletes_the_saved_board_but_not_the_log() {
    let world = with_settings(JIRA);
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let mut store = Store::open(&paths.database).expect("store");
    let meta = Meta {
        columns: Vec::new(),
        me: alex(),
        board: BoardKind::default(),
        synced_at: None,
        account: Some(account()),
    };
    store.save_meta(&meta).expect("save");
    store.replace(&stories()[..1]).expect("save");
    store.append_log(&log()[0]).expect("save");
    drop(store);

    let outcome = world.run(&["logout", "jira"], "");

    assert_eq!(outcome.output, "You were not logged in to Jira.\n");
    assert!(!files_hold(&paths.data_dir, &stories()[0].title));
    let store = Store::open(&paths.database).expect("store");
    assert_eq!(store.load_meta().expect("load"), None);
    assert!(store.load::<Story>().expect("load").items.is_empty());
    assert_eq!(store.recent_log(9).expect("load").items.len(), 1);
}

#[test]
fn a_logout_creates_no_database() {
    let world = with_settings(JIRA);

    let outcome = world.run(&["logout", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert!(!world.paths().database.exists());
}

/// "Logged out" would sound as if it were over.
#[test]
fn a_logout_fails_while_an_engine_is_still_logged_in() {
    let removed =
        "The token is removed from the keyring, but the running engine is still logged in.";
    let nothing =
        "There was no token in the keyring, but the running engine may still be logged in.";
    let broken = "Could not reach your keyring. Start or unlock your keyring and try again. Your \
                  token may still be in the keyring, and the running engine may still be logged in.";
    let next = "Run: cruisectl stop --profile work, then: cruisectl logout jira --profile work";
    let command = ["logout", "jira", "--profile", "work"];
    for (token, why) in [(Some("made-up-token"), removed), (None, nothing)] {
        let world = with_settings(JIRA);
        token.inspect(|token| world.save(token));
        let engine = engine_of(&world, PROTOCOL + 1, 0, Duration::ZERO);

        let outcome = world.run(&command, "");

        assert_eq!(outcome.output, "");
        assert_eq!(failure(outcome), format!("{why} {next}"));
        engine.join().expect("engine");
        assert_eq!(world.token(Service::Jira), None);
    }

    let mut world = with_settings(JIRA);
    world.store = Arc::new(MemoryStore::broken());
    let engine = engine_of(&world, PROTOCOL + 1, 0, Duration::ZERO);
    let outcome = world.run(&command, "");
    assert_eq!(failure(outcome), format!("{broken} {next}"));
    engine.join().expect("engine");
}

#[test]
fn a_logout_fails_if_the_engine_does_not_answer() {
    let mut world = with_settings(JIRA);
    world.save("made-up-token");
    world.tell_limit = Duration::from_millis(200);
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("socket folder");
    let lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let _silent = UnixListener::bind(&paths.socket).expect("bind");
    lock.announce(&paths.socket).expect("should write");

    let error = failure(world.run(&["logout", "jira"], ""));

    assert!(
        error.contains("the running engine is still logged in"),
        "{error}"
    );
}

/// Reads what the client says, but is about to end, so it only says goodbye.
/// The lock stays as long as the sender does.
fn leaving_engine(world: &World) -> (JoinHandle<()>, mpsc::Sender<()>) {
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("socket folder");
    let lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let listener = UnixListener::bind(&paths.socket).expect("bind");
    lock.announce(&paths.socket).expect("should write");
    let (end, ends) = mpsc::channel::<()>();
    let engine = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        stream.set_nonblocking(true).expect("nonblocking");
        runtime().expect("runtime").block_on(async {
            let mut stream = UnixStream::from_std(stream).expect("stream");
            read_frame::<ToEngine>(&mut stream).await.expect("hello");
            let welcome = ToUi::Welcome {
                protocol: PROTOCOL,
                version: "9.9.9".into(),
                busy: 0,
            };
            write_frame(&mut stream, &welcome).await.expect("write");
            read_frame::<ToEngine>(&mut stream).await.expect("read");
            fs::remove_file(&paths.socket).expect("remove");
            write_frame(&mut stream, &ToUi::Bye).await.expect("write");
        });
        let _ = ends.recv_timeout(Duration::from_millis(300));
        drop(lock);
    });
    (engine, end)
}

fn with_a_saved_board() -> World {
    let world = with_settings(JIRA);
    world.save("made-up-token");
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let mut store = Store::open(&paths.database).expect("store");
    store.replace(&stories()[..1]).expect("save");
    drop(store);
    assert!(has_board(&world));
    world
}

fn has_board(world: &World) -> bool {
    files_hold(&world.paths().data_dir, &stories()[0].title)
}

/// It may have read the message or not.
#[test]
fn a_logout_does_not_trust_an_engine_that_is_leaving() {
    let world = with_a_saved_board();
    let (engine, _end) = leaving_engine(&world);

    let outcome = world.run(&["logout", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.output, "Logged out of Jira.\n");
    assert!(!has_board(&world));
    engine.join().expect("engine");
}

#[test]
fn a_logout_fails_if_an_engine_that_is_leaving_does_not_end() {
    let mut world = with_a_saved_board();
    world.leave_limit = Duration::from_millis(50);
    let (engine, _end) = leaving_engine(&world);

    let error = failure(world.run(&["logout", "jira"], ""));

    assert!(error.contains("The token is removed"), "{error}");
    assert!(is_marked(&world.paths().database));
    engine.join().expect("engine");
}

#[test]
fn a_logout_fails_while_another_program_has_locked_the_database() {
    let world = with_a_saved_board();
    let paths = world.paths();
    let other = Connection::open(&paths.database).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");

    let outcome = world.run(&["logout", "jira", "--profile", "work"], "");

    assert_eq!(outcome.output, "");
    let error = failure(outcome);
    let start = "The token is removed from the keyring, but the saved board is still on the disk: ";
    let end = " The next start of cruisectl deletes it. To do it now, \
               run: cruisectl logout jira --profile work";
    assert!(error.starts_with(start) && error.ends_with(end), "{error}");
    assert_eq!(world.token(Service::Jira), None);
    assert!(has_board(&world) && is_marked(&paths.database));

    drop(other);
    let again = world.run(&["logout", "jira"], "");
    assert_eq!(again.result, Ok(()));
    assert!(!has_board(&world) && !is_marked(&paths.database));
}

/// It can crash before it has deleted anything.
#[test]
fn a_logout_leaves_a_note_for_the_next_start() {
    let world = with_a_saved_board();
    let engine = engine_of(&world, PROTOCOL, 0, Duration::ZERO);

    let outcome = world.run(&["logout", "jira"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(
        engine.join().expect("engine"),
        Some(ToEngine::LoggedOut(Service::Jira))
    );
    assert!(is_marked(&world.paths().database));
}

#[test]
fn a_logout_says_how_many_sessions_go_on() {
    for (busy, expected) in [
        (0, "Logged out of Jira.\n"),
        (1, "Logged out of Jira. 1 session goes on.\n"),
        (2, "Logged out of Jira. 2 sessions go on.\n"),
    ] {
        let world = with_a_saved_board();
        let engine = engine_of(&world, PROTOCOL, busy, Duration::ZERO);

        let outcome = world.run(&["logout", "jira"], "");

        assert_eq!(outcome.result, Ok(()));
        assert_eq!(outcome.output, expected);
        engine.join().expect("engine");
    }
}
