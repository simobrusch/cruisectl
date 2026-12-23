//! The questions of `stop`, with an engine that is only a thread. The rest is
//! in `tests/engine.rs`.

use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};

use super::super::tests::World;
use super::*;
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
            let last = read_frame(&mut stream).await.expect("read");
            tokio::time::sleep(stop).await;
            last
        })
    })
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
            "1 agent is working. Stop anyway? [y/N] Stopped.\n",
        ),
        (
            2,
            "YES\n",
            "2 agents are working. Stop anyway? [y/N] Stopped.\n",
        ),
        (
            2,
            "\n",
            "2 agents are working. Stop anyway? [y/N] Nothing was stopped.\n",
        ),
        (
            2,
            "",
            "2 agents are working. Stop anyway? [y/N] Nothing was stopped.\n",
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
        "2 agents are working. To stop anyway, run: cruisectl stop --force --profile work"
    );
    assert_eq!(asked.join().expect("engine"), None);
    std::fs::remove_file(world.paths().socket).expect("remove");

    let forced = engine(&world, 2);
    let outcome = world.run(&["stop", "--force"], "");
    assert_eq!(outcome.output, "Stopped.\n");
    assert_eq!(forced.join().expect("engine"), Some(ToEngine::Shutdown));
}

#[test]
fn it_never_asks_about_the_agents_of_a_demo() {
    for interactive in [true, false] {
        let mut world = World::new();
        world.interactive = interactive;
        let engine = engine(&world, 2);

        let outcome = world.run(&["stop", "--demo"], "");

        assert_eq!(outcome.result, Ok(()));
        assert_eq!(outcome.output, "Stopped.\n");
        assert_eq!(engine.join().expect("engine"), Some(ToEngine::Shutdown));
    }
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
fn the_board_is_only_deleted_while_nobody_has_the_lock() {
    let world = World::new();
    let paths = world.paths();
    paths.create_dirs().expect("folders");
    let lock = Lock::take(&paths.lock).expect("try").expect("free");

    assert!(matches!(delete_board(&paths), Ok(false)));
    assert!(!paths.database.exists());

    drop(lock);
    assert!(matches!(delete_board(&paths), Ok(true)));
}
