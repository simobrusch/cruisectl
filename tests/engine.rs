//! The engine as a process of its own, with real sockets.

#[path = "engine/finding.rs"]
mod finding;
#[path = "engine/keys.rs"]
mod keys;
#[path = "engine/too_large.rs"]
mod too_large;
#[path = "engine/world.rs"]
mod world;

use std::fs::{self, File};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;
use std::process::Output;
use std::time::Instant;

use cruisectl::domain::Action;
use cruisectl::engine::lifecycle::{EngineError, run_engine};
use cruisectl::paths::Profile;
use cruisectl::ports::not_connected;
use cruisectl::protocol::{ActionOutcome, PROTOCOL, ToEngine, ToUi, read_frame, write_frame};
use cruisectl::ui::client::connect_or_start;
use rustix::process::Signal;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use world::*;

const MINE: &str = "PAY-155";
const FREE: &str = "PAY-158";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// On a slow computer, it first says that it is waiting.
fn assert_stopped(stop: &Output) {
    let said = text(&stop.stdout);
    assert!(said.ends_with("Stopped.\n"), "{said}{}", text(&stop.stderr));
}

fn mode(path: &Path) -> u32 {
    let metadata = path.metadata().expect("should exist");
    metadata.permissions().mode() & 0o777
}

#[tokio::test]
async fn second_engine_exits() {
    let world = World::demo();
    let mut client = world.connect().await;

    let second = world.run(&["engine", "--demo"]).await;

    assert_eq!(second.status.code(), Some(0));
    assert_eq!(text(&second.stdout), "The engine is already running.\n");
    let outcome = act(&mut client, 1, move_story(MINE, "In Progress")).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
}

#[tokio::test]
async fn two_uis_that_start_together_share_one_engine() {
    let world = World::demo();

    let (mut a, mut b) = tokio::join!(world.connect(), world.connect());
    act(&mut a, 1, move_story(MINE, "In Progress")).await;

    snapshot(&mut b, |s| column(s, MINE) == Some("In Progress")).await;
    until("one engine is left", || world.running().len() == 1).await;
}

#[tokio::test]
async fn stale_socket_is_replaced() {
    let world = World::demo();
    let mut client = world.connect().await;
    world.signal(Signal::KILL);
    assert!(!says_bye(&mut client).await);
    assert!(world.paths.socket.exists(), "a killed engine leaves it");

    let mut client = world.connect().await;

    snapshot(&mut client, |s| !s.stories.is_empty()).await;
}

#[tokio::test]
async fn state_survives_a_reconnect() {
    let world = World::demo();
    let mut client = world.connect().await;
    let outcome = act(&mut client, 1, move_story(MINE, "In Progress")).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
    let engine = world.running();
    drop(client);

    let mut client = world.connect().await;

    let snapshot = snapshot(&mut client, |_| true).await;
    assert_eq!(column(&snapshot, MINE), Some("In Progress"));
    assert_eq!(world.running(), engine);
}

#[tokio::test]
async fn socket_is_private() {
    let world = World::demo();

    let _client = world.connect().await;

    let metadata = world.paths.socket.symlink_metadata().expect("metadata");
    assert!(metadata.file_type().is_socket());
    assert_eq!(mode(&world.paths.socket), 0o600);
    assert_eq!(mode(&world.paths.runtime_dir), 0o700);
}

#[tokio::test]
async fn two_clients_see_the_same_change() {
    let world = World::demo();
    let (mut a, mut b) = (world.connect().await, world.connect().await);

    act(&mut a, 1, move_story(MINE, "In Progress")).await;
    b.send(ToEngine::Act {
        id: 1,
        account: None,
        action: move_story(FREE, "In Progress"),
        confirmed: true,
    })
    .expect("should send");
    let offer = |message| match message {
        ToUi::CanUndo(offer) => offer,
        _ => None,
    };
    let offer = find(&mut b, offer).await;
    assert_eq!(offer.what, "PAY-158 to In Progress");

    let both = |s: &_| [MINE, FREE].map(|key| column(s, key)) == [Some("In Progress"); 2];
    snapshot(&mut a, both).await;

    // The others hear nothing of what `b` can undo.
    let outcome = act(&mut a, 2, Action::undo(offer.change)).await;
    assert!(matches!(outcome, ActionOutcome::Failed(_)), "{outcome:?}");
    act(&mut b, 2, Action::undo(offer.change)).await;

    let undone = snapshot(&mut a, |s| column(s, FREE) == Some("To Do")).await;
    assert_eq!(column(&undone, MINE), Some("In Progress"));
}

#[tokio::test]
async fn old_protocol_gets_welcome_only() {
    let world = World::demo();
    let mut other = world.connect().await;
    let mut old = UnixStream::connect(&world.paths.socket)
        .await
        .expect("connect");
    let hello = ToEngine::Hello { protocol: 0 };
    write_frame(&mut old, &hello).await.expect("write");

    let welcome = read_frame(&mut old).await.expect("read");
    act(&mut other, 1, move_story(MINE, "In Progress")).await;
    write_frame(&mut old, &ToEngine::Shutdown)
        .await
        .expect("write");
    let next = read_frame(&mut old).await.expect("read");

    assert!(
        matches!(welcome, Some(ToUi::Welcome { protocol: PROTOCOL, ref version, .. })
            if version == env!("CARGO_PKG_VERSION")),
        "{welcome:?}"
    );
    assert_eq!(next, Some(ToUi::Bye), "the change was not sent");
    assert!(says_bye(&mut other).await);
}

#[tokio::test]
async fn broken_frame_closes_only_that_client() {
    let world = World::demo();
    let mut good = world.connect().await;
    let too_long = u32::MAX.to_be_bytes().to_vec();
    let nonsense = [&3_u32.to_be_bytes()[..], b"abc"].concat();
    let no_hello = [&6_u32.to_be_bytes()[..], br#""Sync""#].concat();

    for bytes in [too_long, nonsense, no_hello] {
        let mut bad = UnixStream::connect(&world.paths.socket)
            .await
            .expect("connect");
        bad.write_all(&bytes).await.expect("write");
        // Closing with unread bytes can also reset the connection.
        let end = read_frame::<ToUi>(&mut bad).await;
        assert!(!matches!(end, Ok(Some(_))), "{end:?}");
    }

    let outcome = act(&mut good, 1, move_story(MINE, "In Progress")).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
}

#[tokio::test]
async fn stop_removes_the_socket() {
    let world = World::demo();
    let mut client = world.connect().await;

    let first = world.run(&["stop", "--demo"]).await;

    assert_stopped(&first);
    assert_eq!(first.status.code(), Some(0));
    assert!(!world.paths.socket.exists());
    assert!(says_bye(&mut client).await);
    let second = world.run(&["stop", "--demo"]).await;
    assert_eq!(text(&second.stdout), "The engine isn't running.\n");
    assert_eq!(second.status.code(), Some(0));
}

/// Its agents are made up, so nothing is lost. For real ones, see the tests of
/// the command.
#[tokio::test]
async fn a_demo_stops_although_its_agents_are_working() {
    let world = World::demo();
    let mut client = world.connect().await;
    snapshot(&mut client, |s| !s.sessions.is_empty()).await;

    let output = world.run(&["stop", "--demo"]).await;

    assert_stopped(&output);
    assert!(says_bye(&mut client).await);
    world.until_ended().await;
}

#[tokio::test]
async fn an_engine_can_start_right_after_a_stop() {
    let world = World::demo();
    for _ in 0..5 {
        let mut client = world.connect().await;
        client.send(ToEngine::Shutdown).expect("should send");
        assert!(says_bye(&mut client).await);
    }
}

#[tokio::test]
async fn stopped_means_that_the_database_is_free() {
    let world = World::demo();
    for _ in 0..5 {
        let _client = world.connect().await;

        let output = world.run(&["stop", "--demo"]).await;

        assert_stopped(&output);
        let lock = File::open(&world.paths.lock).expect("open");
        lock.try_lock().expect("should be free");
    }
}

#[tokio::test]
async fn it_works_in_the_data_folder() {
    let world = World::demo();
    let _client = world.connect().await;

    let folder = format!("/proc/{}/cwd", world.running()[0].as_raw_nonzero());

    let data = fs::canonicalize(&world.paths.data_dir).expect("canonical");
    assert_eq!(fs::read_link(folder).expect("read"), data);
}

#[tokio::test]
async fn signals_stop_it_cleanly() {
    for signal in [Signal::TERM, Signal::INT, Signal::QUIT] {
        let world = World::demo();
        let mut client = world.connect().await;

        world.signal(signal);

        assert!(says_bye(&mut client).await, "{signal:?}");
        assert!(!world.paths.socket.exists());
        world.until_ended().await;
    }
}

/// The second signal comes while the engine waits for a client that takes
/// nothing.
#[tokio::test]
async fn a_second_signal_neither_cuts_the_end_short_nor_makes_it_longer() {
    let world = World::demo();
    let mut client = world.connect().await;
    let mut stuck = UnixStream::connect(&world.paths.socket)
        .await
        .expect("connect");
    let hello = ToEngine::Hello { protocol: PROTOCOL };
    write_frame(&mut stuck, &hello).await.expect("write");
    // Every change is a new snapshot, and all of them are more than fits into
    // the connection.
    for number in 0..200 {
        let to = if number % 2 == 0 {
            "To Do"
        } else {
            "In Progress"
        };
        act(&mut client, number, move_story(FREE, to)).await;
    }
    let start = Instant::now();

    world.signal(Signal::TERM);
    assert!(says_bye(&mut client).await);
    world.signal(Signal::TERM);
    world.until_ended().await;

    let took = start.elapsed().as_secs_f32();
    assert!((2.5..15.0).contains(&took), "{took}");
    assert!(world.log().contains("engine stopped"), "{}", world.log());
}

#[tokio::test]
async fn closing_the_terminal_does_not_stop_it() {
    let world = World::demo();
    let mut client = world.connect().await;

    world.signal(Signal::HUP);

    until("it notices", || world.log().contains("terminal")).await;
    let outcome = act(&mut client, 1, move_story(MINE, "In Progress")).await;
    assert!(matches!(outcome, ActionOutcome::Done(_)), "{outcome:?}");
}

#[tokio::test]
async fn a_failed_start_shows_the_end_of_the_log() {
    let world = World::new(&Profile::default());
    world.paths.create_dirs().expect("folders");
    fs::write(&world.paths.database, "not a database, ".repeat(100)).expect("write");

    let error = world.try_connect().await.expect_err("fails").to_string();

    assert!(error.starts_with("The engine did not start."), "{error}");
    assert!(error.contains("is damaged"), "{error}");
}

#[tokio::test]
async fn a_program_that_cannot_run_is_named_as_the_reason() {
    let world = World::demo();

    let missing = world.paths.data_dir.join("missing");
    let result = connect_or_start(&missing, &world.paths, true).await;

    assert_eq!(
        result.expect_err("fails").to_string(),
        "Could not start the engine: entity not found. Start cruisectl again."
    );
}

#[tokio::test]
async fn a_demo_starts_afresh_and_leaves_no_story_in_the_log() {
    let world = World::demo();
    world.paths.create_dirs().expect("folders");
    fs::write(&world.paths.database, "not a database, ".repeat(100)).expect("write");

    let mut client = world.connect().await;
    let fresh = snapshot(&mut client, |s| column(s, MINE).is_some()).await;
    assert_eq!(column(&fresh, MINE), Some("To Do"));
    act(&mut client, 1, move_story(MINE, "In Progress")).await;
    client.send(ToEngine::Shutdown).expect("should send");
    assert!(says_bye(&mut client).await);
    world.until_ended().await;

    let log = world.log();
    assert!(log.contains("started"), "{log}");
    assert!(!log.contains("PAY-"), "{log}");
}

#[tokio::test]
async fn tokens_never_reach_the_log() {
    let world = World::demo();
    world.set_token("started");

    let mut client = world.connect().await;
    client.send(ToEngine::Shutdown).expect("should send");
    assert!(says_bye(&mut client).await);
    world.until_ended().await;

    let log = world.log();
    assert!(log.contains("***"), "{log}");
    assert!(!log.contains("started"), "{log}");
}

#[test]
fn a_demo_never_opens_real_data() {
    let world = World::new(&Profile::default());

    let error = run_engine(&world.paths, |_| not_connected(), true).expect_err("fails");

    assert!(matches!(error, EngineError::NotTheDemo), "{error}");
    assert!(!world.paths.data_dir.exists());
}
