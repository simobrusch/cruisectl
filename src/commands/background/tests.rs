//! The questions of `stop`, with an engine that is only a thread. The rest is
//! in `tests/engine.rs`.

use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};

use uuid::Uuid;

use super::super::tests::World;
use super::*;
use crate::cli::{Cli, Command};
use crate::domain::fixtures::{session, snapshot, work};
use crate::domain::work::Phase;
use crate::domain::{Session, SessionState, Shell, Snapshot};
use crate::engine::lock::Lock;
use crate::protocol::{PROTOCOL, ToEngine, read_frame, write_frame};

/// Takes one client and returns what it says after hello.
fn engine(world: &World, busy: usize) -> JoinHandle<Option<ToEngine>> {
    slow_engine(world, busy, Duration::ZERO)
}

/// Takes this long to stop.
fn slow_engine(world: &World, busy: usize, stop: Duration) -> JoinHandle<Option<ToEngine>> {
    engine_of(world, PROTOCOL + 1, busy, stop)
}

/// Says that it is of a version with this protocol.
pub(in crate::commands) fn engine_of(
    world: &World,
    protocol: u32,
    busy: usize,
    stop: Duration,
) -> JoinHandle<Option<ToEngine>> {
    engine_showing(world, protocol, busy, stop, shown())
}

fn engine_showing(
    world: &World,
    protocol: u32,
    busy: usize,
    stop: Duration,
    shown: Snapshot,
) -> JoinHandle<Option<ToEngine>> {
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("socket folder");
    let lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let listener = UnixListener::bind(&paths.socket).expect("bind");
    lock.announce(&paths.socket).expect("should write");
    thread::spawn(move || {
        let _lock = lock;
        let (stream, _) = listener.accept().expect("accept");
        stream.set_nonblocking(true).expect("nonblocking");
        runtime().expect("runtime").block_on(async {
            let mut stream = tokio::net::UnixStream::from_std(stream).expect("stream");
            read_frame::<ToEngine>(&mut stream).await.expect("hello");
            let welcome = ToUi::Welcome {
                protocol,
                version: "9.9.9".into(),
                busy,
            };
            write_frame(&mut stream, &welcome).await.expect("write");
            if protocol == PROTOCOL {
                let snapshot = ToUi::Snapshot(Box::new(shown));
                write_frame(&mut stream, &snapshot).await.expect("write");
            }
            let last = read_frame(&mut stream).await.expect("read");
            tokio::time::sleep(stop).await;
            last
        })
    })
}

/// Two agents, of which only one still runs, and a shell.
fn shown() -> Snapshot {
    let shell = Shell {
        id: Uuid::from_u128(3),
        folder: "/home/alex/pay".into(),
        state: SessionState::Running { quiet_since: None },
        since: Timestamp::UNIX_EPOCH,
        notes: Vec::new(),
    };
    let working = Session {
        agent: "claude\x1b".into(),
        ..session("PAY-1", SessionState::Working, 1)
    };
    Snapshot {
        demo: false,
        sessions: vec![working, session("PAY-2", SessionState::Finished, 1)],
        shells: vec![shell],
        ..snapshot()
    }
}

#[test]
fn it_names_what_would_end() {
    let world = World::new();
    let engine = engine_of(&world, PROTOCOL, 2, Duration::ZERO);

    let outcome = world.run(&["stop"], "n\n");

    let expected = "2 sessions are running: claude (PAY-1), shell in pay. \
        Stop anyway? [y/N] Nothing was stopped.\n";
    assert_eq!(outcome.output, expected);
    assert_eq!(engine.join().expect("engine"), None);
}

/// They need no question, since a stop ends nothing for good.
#[test]
fn it_names_the_stories_that_agents_go_on_with_later() {
    let world = World::new();
    let works = [("PAY-1", Phase::Checking), ("PAY-2", Phase::Clean)];
    let shown = Snapshot {
        works: Some(works.map(|(story, phase)| work(story, phase, 1)).into()),
        ..snapshot()
    };
    let engine = engine_showing(&world, PROTOCOL, 0, Duration::ZERO, shown);

    let outcome = world.run(&["stop"], "");

    let expected =
        "Agents work on PAY-1. They stop now and go on after the next start.\nStopped.\n";
    assert_eq!(outcome.output, expected);
    assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
}

#[test]
fn it_names_a_story_that_only_waits_to_begin() {
    let world = World::new();
    let shown = Snapshot {
        works: Some(vec![work("PAY-1", Phase::Queued, 1)]),
        ..snapshot()
    };
    let engine = engine_showing(&world, PROTOCOL, 0, Duration::ZERO, shown);

    let outcome = world.run(&["stop"], "");

    let expected =
        "PAY-1 waits to begin and will do so by itself after the next start.\nStopped.\n";
    assert_eq!(outcome.output, expected);
    assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
}

#[test]
fn it_stops_an_idle_engine_of_any_version_without_asking() {
    let world = World::new();
    let engine = engine(&world, 0);

    let outcome = world.run(&["stop"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.output, "Stopped.\n");
    assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
}

#[test]
fn it_asks_before_it_interrupts_agents() {
    let cases = [
        (
            1,
            "y\n",
            "1 session is running. Stop anyway? [y/N] Stopped.\n",
        ),
        (
            2,
            "YES\n",
            "2 sessions are running. Stop anyway? [y/N] Stopped.\n",
        ),
        (
            2,
            "\n",
            "2 sessions are running. Stop anyway? [y/N] Nothing was stopped.\n",
        ),
        (
            2,
            "",
            "2 sessions are running. Stop anyway? [y/N] Nothing was stopped.\n",
        ),
    ];

    for (busy, answer, expected) in cases {
        let world = World::new();
        let engine = engine(&world, busy);

        let outcome = world.run(&["stop"], answer);

        assert_eq!(outcome.result, Ok(()));
        assert_eq!(outcome.output, expected);
        let stopped = engine.join().expect("engine") == Some(ToEngine::Shutdown);
        assert_eq!(stopped, expected.ends_with("Stopped.\n"), "{answer:?}");
    }
}

#[test]
fn without_a_terminal_it_only_stops_agents_by_force() {
    let mut world = World::new();
    world.interactive = false;

    let asked = engine(&world, 2);
    let refused = world.run(&["stop", "--profile", "work"], "y\n");
    assert_eq!(
        refused.result.expect_err("fails"),
        "2 sessions are running. To stop anyway, run: cruisectl stop --force --profile work"
    );
    assert_eq!(asked.join().expect("engine"), None);
    std::fs::remove_file(world.paths().socket).expect("remove");

    let forced = engine(&world, 2);
    let outcome = world.run(&["stop", "--force"], "");
    assert_eq!(outcome.output, "Stopped.\n");
    assert_eq!(forced.join().expect("engine"), Some(ToEngine::Shutdown));
}

/// Whoever follows the advice must get what it promises.
#[test]
fn the_advice_to_stop_by_force_is_a_command_that_works() {
    for args in [
        &["stop"][..],
        &["stop", "--demo"],
        &["stop", "--profile", "work"],
    ] {
        let mut world = World::new();
        world.interactive = false;
        let asked = engine(&world, 1);
        let refused = world.run(args, "").result.expect_err("fails");
        assert_eq!(asked.join().expect("engine"), None);

        let (_, advice) = refused.split_once(" run: ").expect("a command");
        let typed = |args: &[&str]| Cli::try_parse_checked(args.iter().copied());
        let advised = typed(&advice.split(' ').collect::<Vec<_>>()).expect("should parse");
        let meant = typed(&[&["cruisectl"], args].concat()).expect("should parse");
        assert_eq!(advised.command, Some(Command::Stop { force: true }));
        let of = |cli: &Cli| (cli.demo, cli.profile.clone());
        assert_eq!(of(&advised), of(&meant), "{advice}");
    }
}

#[test]
fn a_demo_stops_without_a_question_if_no_shell_runs() {
    for interactive in [true, false] {
        let mut world = World::new();
        world.interactive = interactive;
        let engine = engine(&world, 0);

        let outcome = world.run(&["stop", "--demo"], "");

        assert_eq!(outcome.result, Ok(()));
        assert_eq!(outcome.output, "Stopped.\n");
        assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
    }
}

/// Its agents are made up, but a shell is real.
#[test]
fn a_demo_asks_before_it_ends_a_shell() {
    let world = World::new();
    let demo = Snapshot {
        demo: true,
        ..shown()
    };
    let engine = engine_showing(&world, PROTOCOL, 1, Duration::ZERO, demo);

    let outcome = world.run(&["stop", "--demo"], "n\n");

    let expected = "1 shell is running: shell in pay. Stop anyway? [y/N] Nothing was stopped.\n";
    assert_eq!(outcome.output, expected);
    assert_eq!(engine.join().expect("engine"), None);
    std::fs::remove_file(world.paths().socket).expect("remove");

    let engine = engine_of(&world, PROTOCOL + 1, 2, Duration::ZERO);
    let outcome = world.run(&["stop", "--demo"], "y\n");
    let expected = "2 shells are running. Stop anyway? [y/N] Stopped.\n";
    assert_eq!(outcome.output, expected);
    assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
}

#[tokio::test(start_paused = true)]
async fn only_a_long_wait_is_explained() {
    for (millis, expected) in [(900, 0), (1100, 1)] {
        let mut notices = 0;
        let work = tokio::time::sleep(Duration::from_millis(millis));

        let result = with_notice(work, || {
            notices += 1;
            Ok(())
        });
        result.await.expect("should finish");

        assert_eq!(notices, expected, "{millis} ms");
    }
}

#[test]
fn it_says_that_it_waits_for_the_end() {
    let world = World::new();
    let engine = slow_engine(&world, 0, Duration::from_millis(1200));

    let outcome = world.run(&["stop"], "");

    assert_eq!(outcome.result, Ok(()));
    assert_eq!(
        outcome.output,
        "Waiting for the engine to finish...\nStopped.\n"
    );
    engine.join().expect("engine");
}

/// An engine that starts right now may use the database already.
#[test]
fn the_database_is_only_used_while_nobody_has_the_lock() {
    let world = World::new();
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let lock = Lock::take(&paths.lock).expect("try").expect("free");

    assert!(matches!(
        with_store(&paths, |store| store.forget_board(Copies::Delete)),
        Ok(false)
    ));
    assert!(!paths.database.exists());

    drop(lock);
    assert!(matches!(
        with_store(&paths, |store| store.forget_board(Copies::Delete)),
        Ok(true)
    ));
}
