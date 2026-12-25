//! What happens when the engine or a part of the UI fails.

use std::fs::{self, File};
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use cruisectl::paths::{Paths, Profile};
use cruisectl::protocol::{ToEngine, ToUi, read_frame, write_frame};
use tempfile::TempDir;
use uuid::Uuid;

use super::home::{Home, until};
use super::ui::Ui;

const STOPPED: &str = "The engine stopped. Press r to restart it.";

fn demo(home: &Home) -> Ui {
    let ui = home.open(&["--demo"]);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui
}

#[test]
fn a_killed_engine_comes_back_with_r() {
    let home = Home::new();
    let mut ui = demo(&home);
    let killed = home.engine();

    home.kill_engine();
    ui.wait_for(&[STOPPED]);
    ui.press("r");

    ui.wait_until("connection", |screen| {
        !screen.contains("engine") && screen.contains("PAY-155")
    });
    assert_ne!(home.engine(), killed);
    ui.wait_for(&["The demo started afresh, so your changes are gone."]);
    // It takes orders again.
    ui.command(":board");
    ui.press("L");
    ui.wait_for(&["Moved PAY-155 to In Progress."]);
    ui.quit();
}

/// It has the mark of a sandbox whose engine is gone. The number of that one belongs
/// to this test now, which began later.
#[test]
fn a_new_engine_ends_what_a_killed_one_left() {
    let home = Home::new();
    let space = |name| fs::read_link(format!("/proc/self/ns/{name}")).unwrap_or_default();
    let spaces = format!("{}{}", space("pid").display(), space("time").display());
    let mark = format!("made-up {} 1 {spaces}", std::process::id());
    let mut left = Command::new("sleep");
    let left = left.arg("1000").env("CRUISECTL_SESSION", mark);
    let mut left = left.spawn().expect("should start");

    let ui = demo(&home);
    let begun = Instant::now();
    let mut has_ended = || left.try_wait().expect("should look").is_some();
    while !has_ended() && begun.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(10));
    }
    let was_ended = has_ended();
    let _ = left.kill();
    let _ = left.wait();
    assert!(was_ended);
    ui.quit();
}

#[test]
fn a_failed_restart_says_so_and_can_be_tried_again() {
    let home = Home::new();
    let mut ui = demo(&home);
    let database = home.paths(&Profile::demo()).database;
    home.kill_engine();
    ui.wait_for(&[STOPPED]);
    fs::remove_file(&database).expect("remove");
    fs::create_dir(&database).expect("create");

    ui.press("r");
    ui.wait_for(&["Could not restart the engine. Quit with :q and start again to see why."]);
    ui.command(":board");
    ui.wait_for(&["To Do", STOPPED]);

    fs::remove_dir(&database).expect("remove");
    ui.press("r");
    ui.wait_until("connection", |screen| !screen.contains("engine"));
    ui.quit();
}

/// What the made-up engine does when it is told to stop.
#[derive(Clone, Copy, PartialEq)]
enum When {
    AtOnce,
    /// Only once the client has left.
    Never,
}

/// Behaves like the engine of another version until it is told to stop.
fn old_engine(paths: &Paths, stops: When) -> thread::JoinHandle<()> {
    paths.create_dirs().expect("folders");
    let lock = File::create(&paths.lock).expect("lock");
    lock.try_lock().expect("free");
    let folder = paths.create_socket_dir(&paths.runtime_dir);
    folder.expect("folder for the socket");
    let socket = UnixListener::bind(&paths.socket).expect("bind");
    socket.set_nonblocking(true).expect("should set");
    let place = format!("{}\n{}\n", Uuid::new_v4(), paths.socket.display());
    fs::write(&paths.lock, place).expect("announce");
    let talk = async move {
        let socket = tokio::net::UnixListener::from_std(socket).expect("listen");
        let (mut client, _) = socket.accept().await.expect("accept");
        let hello = read_frame(&mut client).await.expect("read");
        assert!(matches!(hello, Some(ToEngine::Hello { .. })), "{hello:?}");
        let welcome = ToUi::Welcome {
            protocol: 0,
            version: "0.0.9".into(),
            busy: 1,
        };
        write_frame(&mut client, &welcome).await.expect("write");
        let next = read_frame(&mut client).await.expect("read");
        assert_eq!(next, Some(ToEngine::Shutdown));
        if stops == When::Never {
            let next: Option<ToEngine> = read_frame(&mut client).await.expect("read");
            return assert_eq!(next, None);
        }
        write_frame(&mut client, &ToUi::Bye).await.expect("write");
    };
    thread::spawn(move || {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = runtime.enable_all().build().expect("runtime");
        runtime.block_on(talk);
        drop(lock);
    })
}

#[test]
fn an_engine_of_another_version_can_be_replaced() {
    let home = Home::new();
    let engine = old_engine(&home.paths(&Profile::demo()), When::AtOnce);
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&[
        "The engine is version 0.0.9, but this is 0.1.0.",
        "1 session is running and will end.",
        "y Yes",
    ]);

    ui.answer("y");

    ui.wait_for(&["DEMO", "PAY-155"]);
    engine.join().expect("the old engine should stop");
    assert_eq!(home.engines().len(), 1);
    ui.quit();
}

#[test]
fn while_the_old_engine_does_not_stop_the_ui_can_be_used_and_closed() {
    let home = Home::new();
    let engine = old_engine(&home.paths(&Profile::demo()), When::Never);
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["y Yes"]);
    ui.answer("y");
    ui.wait_for(&["Waiting for the engine..."]);

    ui.press("?");
    ui.wait_for(&["Open My work", "Waiting for the engine..."]);
    let start = Instant::now();
    ui.quit();

    // Much less than the UI waits for an engine to stop.
    assert!(start.elapsed() < Duration::from_secs(8));
    engine.join().expect("the client should leave");
}

#[test]
fn an_engine_that_was_kept_can_still_be_replaced() {
    let home = Home::new();
    let engine = old_engine(&home.paths(&Profile::demo()), When::AtOnce);
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["y Yes"]);

    ui.press("n");
    ui.wait_for(&["The engine is another version. Restart it with r, or quit with :q."]);
    assert!(!ui.shows("Loading..."), "{}", ui.text());
    ui.press("r");
    ui.wait_for(&["y Yes"]);
    ui.answer("y");

    ui.wait_for(&["DEMO", "PAY-155"]);
    engine.join().expect("the old engine should stop");
    ui.quit();
}

/// Nobody can tell whether its session is made up or a shell.
#[test]
fn a_kept_engine_of_a_demo_stops_after_a_question() {
    let home = Home::new();
    let engine = old_engine(&home.paths(&Profile::demo()), When::AtOnce);
    let mut ui = home.open(&["--demo"]);
    ui.wait_for(&["y Yes"]);
    ui.press("n");
    ui.wait_for(&["The engine is another version."]);

    ui.command(":shutdown");
    ui.wait_for(&["y Yes"]);
    ui.answer("y");

    ui.wait_for(&["The engine stopped. Press r to restart it."]);
    engine.join().expect("the engine should stop");
    ui.quit();
}

#[test]
fn connecting_again_to_a_running_demo_is_not_a_fresh_start() {
    let home = Home::new();
    let mut ui = demo(&home);
    home.kill_engine();
    ui.wait_for(&[STOPPED]);
    // Another UI starts an engine first.
    let other = demo(&home);

    ui.press("r");

    ui.wait_until("connected again", |screen| {
        screen.contains("PAY-155") && !screen.contains("engine")
    });
    assert!(!ui.shows("afresh"), "{}", ui.text());
    home.engine();
    ui.quit();
    other.quit();
}

/// Holds the lock without a socket, as an engine does while it stops.
fn stopping_engine(paths: &Paths) -> File {
    let lock = File::create(&paths.lock).expect("lock");
    until("the lock is free", || lock.try_lock().is_ok());
    lock
}

#[test]
fn a_restart_waits_for_an_engine_that_is_stopping() {
    let home = Home::new();
    let mut ui = demo(&home);
    home.kill_engine();
    ui.wait_for(&[STOPPED]);
    let lock = stopping_engine(&home.paths(&Profile::demo()));

    ui.press("r");
    ui.wait_for(&["Waiting for the engine..."]);
    // The UI can be used in the meantime.
    ui.command(":board");
    ui.wait_for(&["To Do", "In Progress", "Waiting for the engine..."]);
    ui.press("L");
    ui.wait_for(&["The engine isn't ready yet."]);
    assert!(home.engines().is_empty());
    drop(lock);

    ui.wait_for(&["The demo started afresh, so your changes are gone."]);
    home.engine();
    ui.quit();
}

#[test]
fn a_slow_start_says_so_and_leaves_nothing_behind() {
    let home = Home::new();
    let paths = home.paths(&Profile::demo());
    paths.create_dirs().expect("folders");
    let lock = stopping_engine(&paths);
    let ui = home.open(&["--demo"]);

    ui.wait_for(&["Waiting for the engine..."]);
    drop(lock);

    ui.wait_for(&["DEMO", "PAY-155"]);
    let after = ui.quit();
    assert!(!after.contains("Waiting"), "{after}");
}

#[test]
fn an_update_while_it_runs_is_explained() {
    // On the same disk as the program, so that a link is enough.
    let folder = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("temp dir");
    let program = folder.path().join("cruisectl");
    fs::hard_link(env!("CARGO_BIN_EXE_cruisectl"), &program).expect("link");
    let home = Home::new().with_program(program.clone());
    let mut ui = demo(&home);
    fs::remove_file(program).expect("remove");
    home.kill_engine();
    ui.wait_for(&[STOPPED]);

    ui.press("r");

    ui.wait_for(&["cruisectl was updated or removed. Close it with :q and start it again."]);
    assert!(home.engines().is_empty());
    ui.quit();
}
