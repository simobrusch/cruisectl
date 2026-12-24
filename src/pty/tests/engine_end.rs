//! What becomes of programs when the engine ends in an orderly way.

use std::time::{Duration, Instant};

use tokio::runtime::{Builder, Runtime};

use super::super::start::start_sending;
use super::super::*;
use super::fake::{Fake, Shell, has_sandbox, read_until, wait_until, with_variable};

const LIMIT: Duration = Duration::from_secs(2);

fn runtime() -> Runtime {
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.expect("a runtime")
}

/// How a runtime can end.
const WAYS: [fn(Runtime); 2] = [drop, |runtime| runtime.shutdown_timeout(LIMIT)];

/// A shell that somebody types into, with a job in the background. Such a shell
/// tells its jobs when its terminal is closed, but only if it still can.
async fn with_job(shell: &Shell) -> Running {
    let mut launch = shell.launch("");
    launch.program = "/bin/bash".into();
    launch.args = ["--norc", "--noprofile", "-i"].map(Into::into).into();
    // Otherwise it would add to the user's own history.
    let home = shell.folder.path().display().to_string();
    launch.env.push(("HOME".into(), home));
    let running = start(launch).expect("should start");
    // The answer to the second line shows that it has the job on its list. The
    // quotes keep what is typed from looking like the answer.
    let typed = b"sleep 1007 &\recho rea''dy\r";
    running.write(typed).expect("should write");
    read_until(&running, "ready").await;
    // A job that just becomes `sleep` has no variables for a moment.
    wait_until(|| shell.all().len() == 2).await;
    running
}

#[test]
fn a_shell_and_its_jobs_end_with_the_runtime() {
    for end in WAYS {
        let shell = Shell::new();
        let first = runtime();
        first.block_on(async {
            let running = with_job(&shell).await;
            // As in the engine, where a task has it.
            tokio::spawn(async move { running.wait().await });
            tokio::task::yield_now().await;
        });
        end(first);
        runtime().block_on(wait_until(|| shell.all().is_empty()));
    }
}

/// This shell tells its jobs nothing, and it needs a moment for itself.
///
/// It has to be `bash`: with `set -m`, `dash` wants to make each command the
/// one in front. Once the terminal is closed, that is an error which ends it
/// before it saves, also without any signal from us.
#[test]
fn a_shell_can_save_something_and_its_jobs_hear_of_the_end() {
    for end in WAYS {
        let shell = Shell::new();
        let script = "set -m; sleep 1007 & trap 'sleep 0.3; : >saved; exit' HUP; \
                      echo ready; while :; do sleep 0.01; done";
        let first = runtime();
        first.block_on(async {
            let mut launch = shell.launch(script);
            launch.program = "/bin/bash".into();
            let running = start(launch).expect("should start");
            read_until(&running, "ready").await;
            tokio::spawn(async move { running.wait().await });
            tokio::task::yield_now().await;
        });
        end(first);
        runtime().block_on(wait_until(|| shell.all().is_empty()));
        assert!(shell.path("saved").exists());
    }
}

#[test]
fn an_agent_ends_with_the_runtime() {
    if !has_sandbox() {
        return;
    }
    for end in WAYS {
        let fake = Fake::new();
        let mark = fake.root.display().to_string();
        let script = "setsid sleep 1000 & trap '' HUP; echo ready; while :; do sleep 1; done";
        let mut launch = fake.launch(script, fake.agent());
        launch.env.push(("LC_NAME".into(), mark.clone()));
        let first = runtime();
        first.block_on(async {
            let running = start(launch).expect("should start");
            read_until(&running, "ready").await;
            tokio::spawn(async move { running.wait().await });
            tokio::task::yield_now().await;
        });
        end(first);
        let all = || with_variable(&format!("LC_NAME={mark}")).len();
        runtime().block_on(wait_until(|| all() == 0));
    }
}

/// Ignores the closed terminal, but has it open.
const STUBBORN: &str = "trap '' HUP; echo ready; while :; do sleep 0.05; done";

#[tokio::test]
async fn all_can_be_stopped_within_one_limit() {
    let shells = [Shell::new(), Shell::new(), Shell::new()];
    let mut all = vec![with_job(&shells[0]).await];
    all.push(shells[1].start(&format!("({STUBBORN}) & read -r _")));
    // One that needs a moment, and doesn't get it if it has to wait for others.
    let slow = "trap 'sleep 0.3; : >saved; exit' HUP; echo ready; while :; do sleep 0.01; done";
    all.push(shells[2].start(slow));
    let fake = Fake::new();
    if has_sandbox() {
        let launch = fake.launch(STUBBORN, fake.agent());
        all.push(start(launch).expect("should start"));
    }
    for one in &all[1..] {
        read_until(one, "ready").await;
    }
    let begin = Instant::now();

    let results = stop_all(&all, LIMIT).await;

    assert!(shells[2].path("saved").exists());
    assert!(begin.elapsed() < LIMIT + Duration::from_millis(500));
    assert_eq!(results, vec![Stopped::Gone; all.len()]);
    assert!(shells.iter().all(|shell| shell.all().is_empty()));
}

#[tokio::test]
async fn one_that_can_not_be_ended_does_not_hold_up_the_others() {
    let (first, second) = (Shell::new(), Shell::new());
    let launch = first.launch(&format!("({STUBBORN}) & read -r _"));
    let first = start_sending(launch, None, |_, _| {}).expect("should start");
    read_until(&first, "ready").await;
    let second = second.start("sleep 1000");
    let begin = Instant::now();
    let results = stop_all([&first, &second], LIMIT).await;
    assert!(begin.elapsed() < LIMIT + Duration::from_millis(500));
    assert!(matches!(results[0], Stopped::Left { .. }), "{results:?}");
    assert_eq!(results[1], Stopped::Gone);
}
