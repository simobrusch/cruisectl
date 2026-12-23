use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

use crate::git::GitError;
use crate::git::run::{Limits, Output, Pipes, run};

const PATIENCE: Duration = Duration::from_secs(20);

async fn shell(script: &str, time: Duration, output: usize) -> Result<Output, GitError> {
    run(
        Command::new("/bin/sh").args(["-c", script]),
        Limits { time, output },
        Pipes::default(),
    )
    .await
}

/// A script that ignores the request to stop, as does its child.
fn stubborn(folder: &Path) -> String {
    let file = folder.join("numbers");
    let file = file.display();
    format!(
        "trap '' TERM; sleep 600 & echo $$ $! > {file}.new; mv {file}.new {file}; wait; sleep 600"
    )
}

async fn numbers(folder: &Path) -> Vec<String> {
    let start = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(folder.join("numbers")) {
            return text.split_whitespace().map(str::to_string).collect();
        }
        assert!(start.elapsed() < PATIENCE, "should start");
        sleep(Duration::from_millis(10)).await;
    }
}

/// A process that ended but was not waited for doesn't run any more.
fn is_running(number: &str) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", number])
        .output();
    let state = String::from_utf8(output.expect("ps").stdout).expect("text");
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

async fn wait_until_ended(numbers: &[String]) {
    let start = Instant::now();
    while numbers.iter().any(|number| is_running(number)) {
        assert!(start.elapsed() < PATIENCE, "{numbers:?} should end");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_output_and_the_code_come_back() {
    let script = "echo out; printf 'one\\033[31m\\ntwo https://a:b@c/d\\n' >&2; exit 3";
    let output = shell(script, PATIENCE, 100).await.expect("should run");

    assert_eq!(output.code, Some(3));
    assert_eq!(output.text, b"out\n");
    assert_eq!(output.errors, "one[31m\ntwo https://c/d");
}

#[tokio::test]
async fn only_the_end_of_long_errors_is_kept() {
    let script = "yes error | head -n 100000 >&2; echo last >&2";
    let output = shell(script, PATIENCE, 100).await.expect("should run");

    assert!(output.errors.len() <= 4096);
    assert!(output.errors.ends_with("error\nlast"));
}

/// The start of an address could be cut off, and then its login looks like
/// any other text.
#[tokio::test]
async fn half_a_line_of_an_error_is_dropped() {
    let script = "printf 'https://alex:' >&2; yes s3cret | head -c 5000 | tr '\\n' - >&2; \
        printf '@host/pay\\nlast\\n' >&2";
    let output = shell(script, PATIENCE, 100).await.expect("should run");

    assert_eq!(output.errors, "last");
}

#[tokio::test]
async fn too_much_output_stops_it() {
    let error = shell("yes", PATIENCE, 1000).await.expect_err("too much");
    assert_eq!(error, GitError::TooMuchOutput);
    let exact = shell("printf 12345", PATIENCE, 5).await.expect("fits");
    assert_eq!(exact.text, b"12345");
}

#[tokio::test]
async fn it_ends_with_its_children_when_the_time_is_up() {
    let folder = TempDir::new().expect("temp dir");
    let script = stubborn(folder.path());

    let error = shell(&script, Duration::from_secs(1), 100)
        .await
        .expect_err("hangs");

    assert_eq!(error, GitError::TimedOut);
    wait_until_ended(&numbers(folder.path()).await).await;
}

#[tokio::test]
async fn a_child_that_outlives_it_ends_too() {
    let folder = TempDir::new().expect("temp dir");
    let file = folder.path().join("numbers");
    let script = format!("sleep 600 & echo $! > '{}'", file.display());

    let error = shell(&script, Duration::from_secs(1), 100).await;

    assert_eq!(error.expect_err("hangs"), GitError::TimedOut);
    wait_until_ended(&numbers(folder.path()).await).await;
}

#[tokio::test]
async fn it_ends_with_its_children_when_nobody_waits_any_more() {
    let folder = TempDir::new().expect("temp dir");
    let script = stubborn(folder.path());

    let numbers = tokio::select! {
        _ = shell(&script, PATIENCE, 100) => panic!("should hang"),
        numbers = numbers(folder.path()) => numbers,
    };

    assert_eq!(numbers.len(), 2);
    wait_until_ended(&numbers).await;
}

#[test]
fn it_ends_with_its_children_when_the_runtime_ends() {
    let folder = TempDir::new().expect("temp dir");
    let script = stubborn(folder.path());
    let runtime = || {
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_all().build().expect("runtime")
    };

    let numbers = runtime().block_on(async {
        tokio::spawn(async move { shell(&script, PATIENCE, 100).await });
        numbers(folder.path()).await
    });

    runtime().block_on(wait_until_ended(&numbers));
}

#[tokio::test]
async fn a_helper_that_stays_holds_nothing_up() {
    let script = "sleep 5 >/dev/null & echo done";
    let output = timeout(Duration::from_secs(4), shell(script, PATIENCE, 100)).await;
    assert_eq!(
        output.expect("in time").expect("should run").text,
        b"done\n"
    );
}

#[tokio::test]
async fn a_missing_program_is_an_error() {
    let mut command = Command::new("/missing/git");
    let limits = Limits {
        time: PATIENCE,
        output: 1,
    };
    let error = run(&mut command, limits, Pipes::default())
        .await
        .expect_err("missing");
    assert_eq!(error, GitError::Failed("entity not found".to_string()));
}
