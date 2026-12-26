//! Engines that behave badly. The good ones are in `tests/engine.rs`.

use std::os::unix::fs::PermissionsExt;

use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixListener;

use super::*;
use crate::demo;
use crate::engine::Engine;
use crate::engine::lock::{Lock, wait_until_free};
use crate::paths::{Folders, Profile};
use crate::protocol::ActionOutcome;
use crate::store::Store;

pub(in crate::ui) fn paths(temp: &TempDir) -> Paths {
    let folders = Folders {
        config: temp.path().join("config"),
        data: temp.path().join("data"),
        runtime: Some(temp.path().join("run")),
        temp: temp.path().to_path_buf(),
    };
    let uid = rustix::process::getuid().as_raw();
    let paths = Paths::in_folders(&folders, uid, &Profile::default());
    paths.create_dirs().expect("folders");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("socket folder");
    paths
}

/// A socket that people find, and the lock that keeps it so.
pub(in crate::ui) fn listen(paths: &Paths) -> (UnixListener, Lock) {
    let lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let listener = UnixListener::bind(&paths.socket).expect("bind");
    lock.announce(&paths.socket).expect("should write");
    (listener, lock)
}

/// The lock of an engine that stops: it has named a socket, which is gone.
fn stopping(paths: &Paths) -> Lock {
    let (_, lock) = listen(paths);
    std::fs::remove_file(&paths.socket).expect("remove");
    lock
}

async fn failure(program: &str, paths: &Paths, limit: Duration) -> String {
    let limits = Limits {
        stop: limit,
        start: limit,
        idle: limit,
    };
    let result = start_within(Path::new(program), paths, false, limits).await;
    result.expect_err("fails").to_string()
}

/// Answers one client with these bytes, whatever it says.
pub(in crate::ui) async fn answer(listener: &UnixListener, bytes: &[u8]) -> UnixStream {
    let (mut stream, _) = listener.accept().await.expect("accept");
    let hello = read_frame(&mut stream).await.expect("read");
    assert_eq!(hello, Some(ToEngine::Hello { protocol: PROTOCOL }));
    stream.write_all(bytes).await.expect("write");
    stream
}

pub(in crate::ui) async fn framed(message: &ToUi) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, message).await.expect("write");
    bytes
}

pub(in crate::ui) fn welcome() -> ToUi {
    ToUi::Welcome {
        protocol: PROTOCOL,
        version: "0.1.0".into(),
        busy: 0,
    }
}

#[tokio::test]
async fn nobody_is_there_without_a_lock() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);

    let missing = connect(&paths).await;
    let (listener, lock) = listen(&paths);
    drop((listener, lock));
    wait_until_free(&paths.lock);
    let stale = connect(&paths).await;

    assert!(paths.socket.exists());
    assert!(matches!(missing, Ok(None)), "{missing:?}");
    assert!(matches!(stale, Ok(None)), "{stale:?}");
}

#[tokio::test]
async fn an_engine_that_holds_the_lock_but_does_not_listen_is_no_answer() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, _lock) = listen(&paths);
    drop(listener);
    let limit = Duration::from_millis(10);

    let connected = connect_within(&paths, limit).await;
    let started = failure("/bin/true", &paths, limit).await;

    let error = connected.expect_err("fails").to_string();
    assert_eq!(error, "The engine does not answer. Try again in a moment.");
    assert_eq!(started, error);
}

#[tokio::test]
async fn an_engine_that_fails_at_once_is_reported_at_once() {
    let temp = TempDir::new().expect("temp dir");

    let error = failure("/bin/false", &paths(&temp), Duration::from_secs(60)).await;

    assert_eq!(
        error,
        "The engine did not start. It ended with exit status: 1 and logged nothing. Try again."
    );
}

#[tokio::test]
async fn an_engine_that_never_listens_is_given_up() {
    let temp = TempDir::new().expect("temp dir");

    let limits = Limits {
        stop: Duration::from_secs(60),
        start: Duration::from_secs(60),
        idle: Duration::from_millis(100),
    };
    let start = Instant::now();

    let result = start_within(Path::new("/bin/true"), &paths(&temp), false, limits).await;

    let error = result.expect_err("fails").to_string();
    assert!(error.starts_with("The engine did not start."), "{error}");
    assert!(start.elapsed() < limits.stop / 2);
}

/// Each run adds a line to `starts`. Then the script goes on, as long as its
/// folder is there.
fn program(temp: &TempDir, then: &str) -> PathBuf {
    let program = temp.path().join("program");
    let script = format!(
        "#!/bin/sh\nhome=$(dirname \"$0\")\necho >> \"$home/starts\"\n\
         while [ -e \"$home/starts\" ]; do\n{then}\nsleep 0.02\ndone\n"
    );
    std::fs::write(&program, script).expect("write");
    let may_run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&program, may_run).expect("should run");
    program
}

/// A moment passes until the shell has begun and has written its line.
fn starts(temp: &TempDir) -> usize {
    let file = temp.path().join("starts");
    let count = || std::fs::read_to_string(&file).unwrap_or_default().len();
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while count() == 0 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    count()
}

#[tokio::test(start_paused = true)]
async fn a_slow_engine_is_waited_for_as_long_as_it_runs() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let program = program(&temp, "");
    let bytes = framed(&welcome()).await;
    let engine = async {
        sleep(PATIENCE * 3).await;
        let lock = Lock::take(&paths.lock).expect("lock").expect("free");
        sleep(PATIENCE * 3).await;
        let listener = UnixListener::bind(&paths.socket).expect("bind");
        lock.announce(&paths.socket).expect("should write");
        // Even now, its disk can hold it up.
        let (mut stream, _) = listener.accept().await.expect("accept");
        sleep(PATIENCE * 3).await;
        stream.write_all(&bytes).await.expect("write");
        (stream, listener, lock)
    };

    let both = async { tokio::join!(connect_or_start(&program, &paths, false), engine) };
    let both = timeout(START_PATIENCE * 2, both).await;

    let (client, _engine) = both.expect("should connect to the slow engine");
    let client = client.expect("should connect");
    assert!(client.is_new());
    assert_eq!(starts(&temp), 1);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_runs_but_is_never_ready_is_still_starting() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let program = program(&temp, "");
    std::fs::write(paths.log_dir.join("engine-2026-12-01.log"), "old\n").expect("write");
    let start = Instant::now();
    let logs = async {
        sleep(PATIENCE).await;
        let log = paths.log_dir.join("engine-2026-12-02.log");
        std::fs::write(log, "engine started\n").expect("write");
    };

    let (result, ()) = tokio::join!(connect_or_start(&program, &paths, false), logs);

    let error = result.expect_err("fails");
    let expected = format!(
        "The engine is still starting. The disk may be slow. Try again in a moment.\n\
         The end of its log in {}:\nengine started",
        paths.log_dir.display()
    );
    assert!(matches!(error, ClientError::StillStarting(_)), "{error}");
    assert_eq!(error.to_string(), expected);
    assert!(start.elapsed() >= START_PATIENCE);
    assert_eq!(starts(&temp), 1, "no second engine");
}

#[tokio::test]
async fn an_engine_that_fails_after_a_slow_start_is_reported_at_once() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let program = program(&temp, "[ -e \"$home/fails\" ] && exit 3");
    let limits = Limits {
        stop: Duration::from_secs(60),
        start: Duration::from_secs(60),
        idle: Duration::from_millis(20),
    };
    let fail = async {
        // Much longer than anything may be idle.
        sleep(Duration::from_millis(300)).await;
        let log = paths.log_dir.join("engine-2026-12-01.log");
        std::fs::write(log, "engine started\n").expect("write");
        std::fs::write(temp.path().join("fails"), "").expect("write");
    };
    let start = Instant::now();

    let (result, ()) = tokio::join!(start_within(&program, &paths, false, limits), fail);

    // The log alone doesn't say that it has ended.
    let expected = format!(
        "The engine did not start. It ended with exit status: 3. The end of its log in {}:\n\
         engine started",
        paths.log_dir.display()
    );
    assert_eq!(result.expect_err("fails").to_string(), expected);
    assert!(start.elapsed() < limits.start / 2);
}

/// As for a second window, or one that is opened after the first has given up.
#[tokio::test(start_paused = true)]
async fn an_engine_that_someone_else_starts_gets_the_same_time() {
    assert!(START_PATIENCE > STOP_PATIENCE);
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let _lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let start = Instant::now();

    let program = program(&temp, "");
    let error = connect_or_start(&program, &paths, false).await;

    let error = error.expect_err("fails").to_string();
    assert_eq!(error, STILL_STARTING);
    assert!(start.elapsed() >= START_PATIENCE);
    assert!(!temp.path().join("starts").exists(), "no second engine");
}

#[tokio::test(start_paused = true)]
async fn an_engine_gets_its_full_time_after_another_one_failed_to_start() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let program = program(&temp, "");
    let bytes = framed(&welcome()).await;
    let other = Lock::take(&paths.lock).expect("lock").expect("free");
    let engines = async {
        sleep(START_PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        drop(other);
        wait_until_free(&paths.lock);
        sleep(START_PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        let (listener, lock) = listen(&paths);
        (answer(&listener, &bytes).await, listener, lock)
    };

    let both = async { tokio::join!(connect_or_start(&program, &paths, false), engines) };
    let both = timeout(START_PATIENCE * 3, both).await;

    let (client, _engine) = both.expect("should connect to the new engine");
    assert!(client.expect("should connect").is_new());
    assert_eq!(starts(&temp), 1);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_listens_at_the_last_moment_has_time_to_answer() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let lock = Lock::take(&paths.lock).expect("lock").expect("free");
    let bytes = framed(&welcome()).await;
    let engine = async {
        sleep(START_PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        let listener = UnixListener::bind(&paths.socket).expect("bind");
        lock.announce(&paths.socket).expect("should write");
        let (mut stream, _) = listener.accept().await.expect("accept");
        sleep(PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        // It has hung up if this took too long.
        let _ = stream.write_all(&bytes).await;
        (stream, listener)
    };

    let missing = temp.path().join("missing");
    let (client, _engine) = tokio::join!(connect_or_start(&missing, &paths, false), engine);

    assert!(!client.expect("should connect").is_new());
}

/// As if the computer stood still just then.
#[tokio::test]
async fn an_engine_that_stops_at_the_last_moment_is_replaced() {
    let temp = TempDir::new().expect("temp dir");

    let error = failure("/missing", &paths(&temp), Duration::ZERO).await;

    // It got as far as starting the program.
    assert!(error.starts_with("Could not start the engine"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn whoever_only_asks_for_an_engine_hears_that_it_is_still_starting() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let _lock = Lock::take(&paths.lock).expect("lock").expect("free");

    let error = connect(&paths).await.expect_err("fails").to_string();

    assert_eq!(error, STILL_STARTING);
}

/// As if another program held the lock file: the engine can't take the lock, but
/// needs a moment to find that out. Here too, the last one just runs at the end.
#[tokio::test]
async fn engines_that_run_only_for_a_moment_are_given_up() {
    for pause in ["0.2", "0.05"] {
        let temp = TempDir::new().expect("temp dir");
        let program = program(&temp, &format!("sleep {pause}; exit 0"));
        let limits = Limits {
            stop: Duration::from_secs(60),
            start: Duration::from_secs(60),
            idle: Duration::from_millis(500),
        };
        let start = Instant::now();

        let result = start_within(&program, &paths(&temp), false, limits).await;

        assert_eq!(
            result.expect_err("fails").to_string(),
            "The engine did not start. It ended with exit status: 0 and logged nothing. Try again."
        );
        assert!(start.elapsed() < limits.start / 2);
        assert!(starts(&temp) > 1);
    }
}

/// The first one loses against another engine, which is gone by then.
#[tokio::test]
async fn an_engine_that_hangs_after_a_lost_one_is_given_up() {
    let temp = TempDir::new().expect("temp dir");
    let program = program(&temp, "[ $(wc -l < \"$home/starts\") = 1 ] && exit 0");
    let limits = Limits {
        stop: Duration::from_secs(60),
        start: Duration::from_secs(60),
        idle: Duration::from_millis(500),
    };

    let starting = start_within(&program, &paths(&temp), false, limits).await;

    let error = starting.expect_err("fails").to_string();
    assert!(error.starts_with("The engine did not start."), "{error}");
}

#[tokio::test]
async fn anything_but_a_welcome_is_no_answer() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, _lock) = listen(&paths);

    for bytes in [vec![0, 0, 0, 1, b'?'], framed(&ToUi::Bye).await] {
        let (result, _stream) = tokio::join!(connect(&paths), answer(&listener, &bytes));

        assert!(matches!(result, Err(ClientError::NoAnswer)), "{result:?}");
    }
}

#[tokio::test]
async fn a_socket_without_permission_is_an_error() {
    if rustix::process::getuid().is_root() {
        return; // Root may do everything.
    }
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (_listener, _lock) = listen(&paths);
    let closed = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(&paths.socket, closed).expect("chmod");

    let error = connect(&paths).await.expect_err("fails").to_string();

    assert!(error.contains("permission denied"), "{error}");
}

#[tokio::test]
async fn sending_fails_once_the_engine_is_gone() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, _lock) = listen(&paths);
    let welcome = welcome();
    let bytes = framed(&welcome).await;
    let (client, stream) = tokio::join!(connect(&paths), answer(&listener, &bytes));
    let mut client = client.expect("connects").expect("is there");
    drop(stream);

    assert_eq!(client.next().await, Some(welcome));
    assert_eq!(client.next().await, None);
    let failed = async {
        while client.send(ToEngine::Sync).is_ok() {
            tokio::task::yield_now().await;
        }
    };

    timeout(PATIENCE, failed).await.expect("should notice");
}

#[tokio::test(start_paused = true)]
async fn an_engine_has_stopped_once_it_lets_go_of_the_lock() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, lock) = listen(&paths);
    let bytes = framed(&welcome()).await;
    let (client, stream) = tokio::join!(connect(&paths), answer(&listener, &bytes));
    let mut client = client.expect("connects").expect("is there");
    drop(stream);
    // Before any time limit, since the paused clock does not wait for sockets.
    while client.next().await.is_some() {}
    let mut stopping = std::pin::pin!(client.shut_down(&paths));

    let early = timeout(Duration::from_secs(5), &mut stopping).await;
    drop(lock);
    wait_until_free(&paths.lock);

    assert!(early.is_err(), "{early:?}");
    stopping.await.expect("should stop");
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_never_lets_go_is_still_stopping() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, _lock) = listen(&paths);
    let bytes = framed(&welcome()).await;
    let (client, stream) = tokio::join!(connect(&paths), answer(&listener, &bytes));
    let mut client = client.expect("connects").expect("is there");
    drop(stream);
    // Before any time limit, since the paused clock does not wait for sockets.
    while client.next().await.is_some() {}

    let error = client.shut_down(&paths).await.expect_err("fails");

    assert!(matches!(error, ClientError::StillStopping), "{error}");
}

#[tokio::test(start_paused = true)]
async fn an_engine_has_stopped_if_another_one_holds_the_lock() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, lock) = listen(&paths);
    let bytes = framed(&welcome()).await;
    let (client, stream) = tokio::join!(connect(&paths), answer(&listener, &bytes));
    let client = client.expect("connects").expect("is there");
    drop((stream, lock));
    let _next = Lock::take(&paths.lock).expect("lock").expect("free");

    client.shut_down(&paths).await.expect("should have stopped");
}

#[tokio::test]
async fn an_engine_that_took_over_during_the_hello_is_asked_again() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, lock) = listen(&paths);
    let bytes = framed(&welcome()).await;
    let take_over = async {
        let (mut stream, _) = listener.accept().await.expect("accept");
        drop(lock);
        let next = Lock::take(&paths.lock).expect("lock").expect("free");
        next.announce(&paths.socket).expect("should write");
        stream.write_all(&bytes).await.expect("write");
        let second = answer(&listener, &bytes).await;
        (next, stream, second)
    };

    let both = async { tokio::join!(connect(&paths), take_over) };
    let (client, engine) = timeout(PATIENCE, both).await.expect("should ask again");

    let client = client.expect("connects").expect("is there");
    let held = holder(&paths.lock).expect("should look").expect("held");
    assert_eq!(Some(client.run), held.run);
    drop(engine);
}

#[test]
fn whoever_waits_outlasts_the_longest_stop() {
    assert!(STOP_PATIENCE >= LONGEST_STOP + Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn a_start_waits_for_the_longest_stop_first() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let lock = stopping(&paths);
    let start = Instant::now();
    let stop = async {
        sleep(LONGEST_STOP).await;
        drop(lock);
        wait_until_free(&paths.lock);
    };

    let missing = temp.path().join("missing");
    let (result, ()) = tokio::join!(connect_or_start(&missing, &paths, false), stop);

    // It got as far as starting the program.
    let error = result.expect_err("fails");
    assert!(matches!(error, ClientError::Start(_)), "{error}");
    assert!(start.elapsed() >= LONGEST_STOP);
}

/// As in a second `cruisectl stop`.
#[tokio::test(start_paused = true)]
async fn asking_for_an_engine_outlasts_the_longest_stop() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let lock = stopping(&paths);
    let stop = async {
        sleep(LONGEST_STOP).await;
        drop(lock);
        wait_until_free(&paths.lock);
    };

    let (result, ()) = tokio::join!(connect(&paths), stop);

    assert!(matches!(result, Ok(None)), "{result:?}");
}

#[tokio::test(start_paused = true)]
async fn a_new_engine_gets_its_full_time_after_a_long_stop() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let lock = stopping(&paths);
    let start = Instant::now();
    let outcome = ToUi::Outcome {
        id: 1,
        outcome: ActionOutcome::Failed("No.".into()),
    };
    let bytes = [framed(&welcome()).await, framed(&outcome).await].concat();
    let engines = async {
        sleep(STOP_PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        drop(lock);
        wait_until_free(&paths.lock);
        sleep(PATIENCE.saturating_sub(Duration::from_secs(1))).await;
        let (listener, lock) = listen(&paths);
        (answer(&listener, &bytes).await, listener, lock)
    };

    let program = Path::new("/bin/true");
    let both = async { tokio::join!(connect_or_start(program, &paths, false), engines) };
    let both = timeout(STOP_PATIENCE * 2, both).await;

    let (client, _engine) = both.expect("should connect to the new engine");
    let mut client = client.expect("should connect");
    assert!(start.elapsed() > STOP_PATIENCE);
    assert_eq!(client.next().await, Some(welcome()));
    assert_eq!(client.next().await, Some(outcome));
}

#[tokio::test(start_paused = true)]
async fn connecting_takes_no_longer_than_the_first_message() {
    let temp = TempDir::new().expect("temp dir");
    let paths = paths(&temp);
    let (listener, _lock) = listen(&paths);
    let store = Store::open(&paths.database).expect("store");
    let engine = Engine::new(demo::ports(jiff::Timestamp::UNIX_EPOCH), store, true);
    let first = ToUi::Snapshot(Box::new((**engine.subscribe().borrow()).clone()));
    let bytes = [framed(&welcome()).await, framed(&first).await].concat();
    let start = Instant::now();

    let connecting = connect_or_start(Path::new("/bin/false"), &paths, false);
    let (client, _stream) = tokio::join!(connecting, answer(&listener, &bytes));

    let mut client = client.expect("should connect");
    assert_eq!(start.elapsed(), Duration::ZERO);
    assert_eq!(client.next().await, Some(welcome()));
    assert_eq!(client.next().await, Some(first));
}

/// Without a running change, `Bye` comes at once. With one it comes later, but
/// the socket is gone.
#[tokio::test]
async fn a_start_does_not_settle_for_an_engine_that_is_just_stopping() {
    for says_bye in [true, false] {
        let temp = TempDir::new().expect("temp dir");
        let paths = paths(&temp);
        let (listener, lock) = listen(&paths);
        let mut bytes = framed(&welcome()).await;
        if says_bye {
            bytes.extend(framed(&ToUi::Bye).await);
        }
        let stop = async {
            let (mut stream, _) = listener.accept().await.expect("accept");
            if !says_bye {
                std::fs::remove_file(&paths.socket).expect("remove");
            }
            stream.write_all(&bytes).await.expect("write");
            // Gone once the client has given up on this engine.
            while let Ok(Some(_)) = read_frame::<ToEngine>(&mut stream).await {}
            drop((listener, lock));
            wait_until_free(&paths.lock);
        };

        let missing = temp.path().join("missing");
        let both = async { tokio::join!(connect_or_start(&missing, &paths, false), stop) };
        let (result, ()) = timeout(PATIENCE, both).await.expect("should start one");

        // It got as far as starting the program.
        let error = result.expect_err("fails");
        assert!(matches!(error, ClientError::Start(_)), "{error}");
    }
}

#[test]
fn a_file_of_the_parent_is_closed_at_the_start() {
    let open_files = |script: &str| {
        // Opens file 9, as a script does that holds a lock.
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", r#"exec 9</dev/null; exec /bin/sh -c "$@""#, "sh"])
            .args([script, "/bin/ls", "/proc/self/fd"])
            .output()
            .expect("should run");
        String::from_utf8(output.stdout).expect("utf-8")
    };

    let inherited = open_files(r#"exec "$0" "$@""#);
    let closed = open_files(START_WITHOUT_FILES);

    assert!(inherited.lines().any(|file| file == "9"), "{inherited}");
    assert!(!closed.lines().any(|file| file == "9"), "{closed}");
    assert!(closed.lines().any(|file| file == "2"), "{closed}");
}
