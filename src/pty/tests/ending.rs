//! Nothing of ours may stay, and nothing of others may go.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::Signal;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::super::start::start_sending;
use super::super::*;
use super::fake::{
    Fake, Other, Shell, finish, has_sandbox, read_until, temp_dir, wait_until, with_variable,
};

const FOLDER: &str = "CRUISECTL_TEST_PTY_FOLDER";
/// One that ends with its terminal, one that doesn't want to, and two that the
/// user detached.
const CHILDREN: &str = "sleep 1001 & (trap '' HUP TERM INT; while :; do sleep 1; done) & \
    nohup sleep 1002 >/dev/null 2>&1 & setsid sleep 1003 & ";

/// The command lines of what is left of a shell, in order.
fn left(shell: &Shell) -> Vec<String> {
    let line = |id: u32| {
        let line = fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&line)
            .replace('\0', " ")
            .trim_end()
            .to_string()
    };
    let mut all: Vec<_> = shell.all().into_iter().map(line).collect();
    all.sort();
    all
}

/// Waits until all children are what they will be.
async fn all_run(shell: &Shell) {
    let names = ["sleep 1001", "sleep 1002", "sleep 1003"];
    wait_until(|| {
        let left = left(shell);
        left.len() >= 6 && names.iter().all(|name| left.iter().any(|one| one == name))
    })
    .await;
}

#[tokio::test]
async fn a_shell_ends_like_in_any_terminal() {
    let shell = Shell::new();
    let running = shell.start(&format!("{CHILDREN} exec sleep 1000"));
    all_run(&shell).await;
    let start = Instant::now();

    assert_eq!(running.stop().await, Stopped::Gone);

    // Neither of these is ended, as in other terminals.
    assert_eq!(left(&shell), ["sleep 1002", "sleep 1003"]);
    let taken = start.elapsed();
    assert!(taken >= Duration::from_secs(3), "{taken:?}");
    assert!(taken < Duration::from_secs(6), "{taken:?}");
}

#[tokio::test]
async fn a_shell_that_ends_by_itself_leaves_the_same() {
    let shell = Shell::new();
    let running = shell.start(&format!("{CHILDREN} read -r _; exit 3"));
    all_run(&shell).await;
    running.write(b"\r").expect("should write");
    assert_eq!(finish(&running).await.1, Ended::Code(3));
    assert_eq!(left(&shell), ["sleep 1002", "sleep 1003"]);
}

/// The system only tells the shell and the group in front.
#[tokio::test]
async fn jobs_in_the_background_hear_that_the_shell_is_gone() {
    let shell = Shell::new();
    let job = "trap 'echo saved >saved; exit' HUP; : >ready; while :; do sleep 0.01; done";
    let running = shell.start(&format!("set -m; ({job}) & read -r _"));
    wait_until(|| shell.path("ready").exists()).await;
    let start = Instant::now();
    running.write(b"\r").expect("should write");
    finish(&running).await;
    assert!(shell.path("saved").exists());
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn a_dropped_shell_ends_at_once() {
    let shell = Shell::new();
    let running = shell.start(&format!("{CHILDREN} exec sleep 1000"));
    all_run(&shell).await;
    let start = Instant::now();
    drop(running);
    wait_until(|| left(&shell) == ["sleep 1002", "sleep 1003"]).await;
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn an_agent_can_not_detach_anything() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = format!("{CHILDREN} : >\"$TMPDIR/ready\"; exec sleep 1000");
    for is_dropped in [false, true] {
        let mut launch = fake.launch(&script, fake.agent());
        let mark = fake.root.display().to_string();
        launch.env.push(("LC_NAME".into(), mark.clone()));
        let running = start(launch).expect("should start");
        let all = || with_variable(&format!("LC_NAME={mark}")).len();
        wait_until(|| fake.temp.join("ready").exists() && all() >= 7).await;
        if is_dropped {
            drop(running);
            wait_until(|| all() == 0).await;
        } else {
            assert_eq!(running.stop().await, Stopped::Gone);
            assert_eq!(all(), 0);
        }
    }
}

/// They do it when they hear of the end, so the last search still knows them as
/// programs of the shell.
#[tokio::test]
async fn what_detaches_itself_at_the_end_stays() {
    let shell = Shell::new();
    let job = "trap \"exec $1 $2 </dev/null >/dev/null 2>&1\" HUP; echo >ready-$1; \
               while :; do sleep 0.05; done";
    fs::write(shell.path("job"), job).expect("should write");
    // With a group of their own, they only hear of the end from us. They may not lead
    // it, or else `setsid` would go on as another process.
    let mut launch = shell.launch(
        "set -m; (sh ./job setsid 'sleep 1002' & wait) & (sh ./job nohup 'sleep 1003' & wait) & \
         trap '' HUP; while :; do sleep 0.05; done",
    );
    launch.program = "/bin/bash".into();
    let running = start(launch).expect("should start");
    let is_ready = |job| shell.path(job).exists();
    wait_until(|| ["ready-setsid", "ready-nohup"].into_iter().all(is_ready)).await;

    assert_eq!(running.stop().await, Stopped::Gone);

    assert_eq!(left(&shell), ["sleep 1002", "sleep 1003"]);
}

/// The rule for `nohup` is not meant for the program that the user closes.
#[tokio::test]
async fn the_program_itself_always_ends() {
    let shell = Shell::new();
    let script = "trap '' HUP; echo ready; exec sleep 1000 </dev/null >/dev/null 2>&1";
    let running = shell.start(script);
    read_until(&running, "ready").await;
    wait_until(|| left(&shell) == ["sleep 1000"]).await;
    assert_eq!(running.stop().await, Stopped::Gone);
    assert_eq!(running.wait().await, Ended::Signal(9));
    assert!(shell.all().is_empty());
}

/// Root's programs in a shell of the user don't take our signals.
#[tokio::test]
async fn what_can_not_be_ended_is_named() {
    let shell = Shell::new();
    let script = "trap 'echo closed >closed; exit 4' HUP; \
                  sh -c 'trap \"\" HUP; echo ready; while :; do read -r _ </dev/zero; done' & \
                  while :; do sleep 0.01; done";
    let running = start_sending(shell.launch(script), None, |_, _| {});
    let running = running.expect("should start");
    read_until(&running, "ready").await;

    let stopped = running.stop().await;

    let Stopped::Left { processes } = stopped else {
        panic!("it still runs");
    };
    let names: Vec<_> = processes.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["sh"]);
    assert!(shell.all().contains(&processes[0].id));
    // That the terminal was closed, it heard from the system.
    assert!(shell.path("closed").exists());
    assert_eq!(running.wait().await, Ended::Code(4));
}

/// Nobody would wake it if we were killed before we could end it.
#[tokio::test]
async fn nothing_of_a_shell_is_ever_frozen() {
    static SENT: Mutex<Vec<Signal>> = Mutex::new(Vec::new());
    let shell = Shell::new();
    // The shell itself is ended in another way, which isn't recorded here.
    let script = "trap '' HUP; (while :; do sleep 0.01; done) & echo ready; wait";
    let running = start_sending(shell.launch(script), None, |one, signal| {
        SENT.lock().expect("a list").push(signal);
        one.send(signal);
    });
    let running = running.expect("should start");
    read_until(&running, "ready").await;

    drop(running);
    wait_until(|| shell.all().is_empty()).await;

    let sent = SENT.lock().expect("a list");
    assert!(sent.contains(&Signal::KILL) && !sent.contains(&Signal::STOP));
}

/// Such a child is not known by a variable or its parents.
#[tokio::test]
async fn children_without_parents_are_found_in_the_session() {
    let shell = Shell::new();
    let name = shell.path("child").display().to_string();
    // `set -m` gives it a group of its own, which is not ended with the first.
    // It ends with the folder, should the test fail.
    // The name is put together later, so that no other command line has it.
    let folder = shell.folder.path().display();
    let child =
        "env -i sh -c \"trap '' HUP; while [ -e $folder ]; do sleep 0.1; done; : $folder/child\"";
    let script = format!("folder='{folder}'; set -m; ({child} &); exec sleep 1000");
    let running = shell.start(&script);
    wait_until(|| with_argument(&name) == 1).await;
    assert_eq!(running.stop().await, Stopped::Gone);
    assert_eq!(with_argument(&name), 0);
}

/// How many processes have this in their command line.
fn with_argument(text: &str) -> usize {
    let entries = std::fs::read_dir("/proc").expect("Linux");
    let lines = entries.filter_map(|entry| {
        let line = std::fs::read(entry.ok()?.path().join("cmdline")).ok()?;
        Some(String::from_utf8_lossy(&line).into_owned())
    });
    lines.filter(|line| line.contains(text)).count()
}

#[tokio::test]
async fn a_shell_may_end_by_itself() {
    let shell = Shell::new();
    let script = "trap 'echo bye >bye; exit 5' HUP; echo ready; while :; do sleep 0.01; done";
    let running = shell.start(script);
    read_until(&running, "ready").await;
    let start = Instant::now();

    let (stopped, piece) = tokio::join!(running.stop(), running.read());

    assert_eq!((stopped, piece), (Stopped::Gone, None));
    assert_eq!(running.wait().await, Ended::Code(5));
    assert_eq!(
        fs::read_to_string(shell.path("bye")).expect("read"),
        "bye\n"
    );
    assert!(start.elapsed() < Duration::from_secs(3));
}

/// Its last words are still there, unlike those of a shell.
#[tokio::test]
async fn an_agent_may_end_by_itself_and_gets_three_seconds() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    for (last, expected) in [("exit 5", Ended::Code(5)), (":", Ended::Signal(9))] {
        let script =
            format!("trap 'echo bye; {last}' HUP; echo ready; while :; do sleep 0.01; done");
        let running = start(fake.launch(&script, fake.agent())).expect("should start");
        read_until(&running, "ready").await;
        let start = Instant::now();

        let (stopped, (text, ended)) = tokio::join!(running.stop(), finish(&running));

        assert_eq!((stopped, ended), (Stopped::Gone, expected));
        assert!(text.contains("bye"), "{text:?}");
        let has_waited = start.elapsed() >= Duration::from_secs(3);
        assert_eq!(has_waited, expected == Ended::Signal(9));
        assert!(start.elapsed() < Duration::from_secs(6));
    }
}

#[tokio::test]
async fn others_survive() {
    let shell = Shell::new();
    let mut other = Command::new("sleep");
    let other = other.arg("1000").env("CRUISECTL_SESSION", "another");
    let mut other = Other(other.spawn().expect("should start"));
    let second = shell.start("echo ready; read -r line; echo \"got $line\"");
    read_until(&second, "ready").await;

    let first = shell.start("echo ready; exec sleep 1000");
    read_until(&first, "ready").await;
    assert_eq!(first.stop().await, Stopped::Gone);

    assert!(other.0.try_wait().expect("should look").is_none());
    second.write(b"it\r").expect("should write");
    assert!(finish(&second).await.0.contains("got it"));
}

#[tokio::test]
async fn a_shell_has_no_mark_of_ours() {
    // An engine that is started in it would hand the mark on to others.
    let (text, _) = finish(&Shell::new().start("env")).await;
    assert!(text.contains("LC_NAME="), "{text}");
    assert!(!text.contains("CRUISECTL_"), "{text}");
}

#[tokio::test]
async fn stopping_twice_and_after_the_end_is_harmless() {
    let shell = Shell::new();
    let running = shell.start("echo ready; exec sleep 1000");
    read_until(&running, "ready").await;
    let (one, two) = tokio::join!(running.stop(), running.stop());
    assert_eq!((one, two), (Stopped::Gone, Stopped::Gone));
    assert_eq!(running.stop().await, Stopped::Gone);
    assert_eq!(running.wait().await, Ended::Signal(1));
}

/// `bwrap` ends with the thread that started it.
#[tokio::test]
async fn the_thread_that_starts_an_agent_may_end() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let launch = fake.launch("echo ready; read -r line; echo \"got $line\"", fake.agent());
    let runtime = Handle::current();
    let (sender, receiver) = oneshot::channel();
    let starting = thread::spawn(move || {
        let _runtime = runtime.enter();
        let running = start(launch).expect("should start");
        // By now, `bwrap` has asked the system to be ended with its parent.
        runtime.block_on(read_until(&running, "ready"));
        let task = fs::read_link("/proc/thread-self").expect("Linux");
        let _ = sender.send((running, Path::new("/proc").join(task)));
    });
    let (running, task) = receiver.await.expect("should start");
    starting.join().expect("should not panic");
    // Only then has the system told the children.
    wait_until(|| !task.exists()).await;
    running.write(b"it\r").expect("should write");
    let (text, ended) = finish(&running).await;
    assert!(text.contains("got it"), "{text:?}");
    assert_eq!(ended, Ended::Code(0));
}

/// Plays an engine that is killed while it has an agent.
#[tokio::test]
#[ignore = "started by the next test, in a process of its own"]
async fn engine_that_gets_killed() {
    let mark = std::env::var(FOLDER).expect("set by the next test");
    let fake = Fake::new();
    let script = format!("{CHILDREN} exec sleep 1000");
    let mut launch = fake.launch(&script, fake.agent());
    launch.env.push(("LC_NAME".into(), mark));
    finish(&start(launch).expect("should start")).await;
}

#[tokio::test]
async fn no_agent_survives_a_killed_engine() {
    if !has_sandbox() {
        return;
    }
    // The helper can't clean up, so its files are in here as well.
    let folder = temp_dir();
    let mark = folder.path().canonicalize().expect("a path");
    let all = || with_variable(&format!("LC_NAME={}", mark.display())).len();
    let test = "pty::tests::ending::engine_that_gets_killed";
    let engine = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", test, "--ignored"])
        .env(FOLDER, &mark)
        .env("TMPDIR", &mark)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let engine = Other(engine.expect("should start"));
    wait_until(|| all() >= 7).await;

    drop(engine);

    wait_until(|| all() == 0).await;
}
