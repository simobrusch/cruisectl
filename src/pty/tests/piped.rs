//! Agents without a terminal.

use std::fs;
use std::time::{Duration, Instant};

use tokio::time::{sleep, timeout};

use super::super::*;
use super::fake::{Fake, PATIENCE, Shell, has_sandbox, wait_until, with_variable};

fn begin(fake: &Fake, script: &str, input: Vec<u8>) -> Piped {
    start_piped(fake.launch(script, fake.agent()), input).expect("should start")
}

/// What it wrote, what it complained about, and how it ended.
async fn finish(piped: &Piped) -> (String, String, Ended) {
    let reading = async {
        let mut all = Vec::new();
        while let Some(piece) = piped.read().await {
            all.extend(piece);
        }
        let text = String::from_utf8_lossy(&all).into_owned();
        (text, piped.errors().await, piped.wait().await)
    };
    timeout(PATIENCE, reading).await.expect("should end")
}

#[tokio::test]
async fn input_output_and_errors_are_kept_apart() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let piped = begin(&fake, "wc -c; echo bad >&2; exit 4", vec![b'a'; 3_000_000]);
    let (text, errors, ended) = finish(&piped).await;
    assert_eq!((text.trim(), errors.as_str()), ("3000000", "bad\n"));
    assert_eq!(ended, Ended::Code(4));
    // Asking again is no problem.
    assert_eq!(piped.read().await, None);
    assert_eq!(piped.stop().await, Stopped::Gone);
}

#[tokio::test]
async fn a_program_that_reads_nothing_holds_nothing_up() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let begun = Instant::now();
    let piped = begin(&fake, "echo done; exec sleep 1000", vec![b'a'; 10_000_000]);
    assert_eq!(piped.read().await.as_deref(), Some(&b"done\n"[..]));
    assert_eq!(timeout(PATIENCE, piped.stop()).await, Ok(Stopped::Gone));
    // `sleep` ends when it is asked to.
    assert!(begun.elapsed() < Duration::from_secs(9));
}

#[tokio::test]
async fn it_has_no_terminal_and_a_session_of_its_own() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = "[ -t 0 ] || [ -t 1 ] || [ -t 2 ] && echo terminal; \
         (true </dev/tty) 2>/dev/null && echo terminal; cut -d' ' -f6 /proc/self/stat";
    let (text, _, _) = finish(&begin(&fake, script, Vec::new())).await;
    // 0 would stand for a session outside.
    assert!(text.trim().parse::<u32>().is_ok_and(|id| id > 0), "{text}");
}

/// As with Ctrl+C.
#[tokio::test]
async fn it_is_asked_to_end_and_can_still_say_something() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    // A shell that is just starting something hears of it only after that.
    let script = "trap 'echo last words; exit 7' INT; echo ready; while :; do sleep 0.1; done";
    let piped = begin(&fake, script, Vec::new());
    assert_eq!(piped.read().await.as_deref(), Some(&b"ready\n"[..]));
    let (stopped, (text, _, ended)) = tokio::join!(piped.stop(), finish(&piped));
    assert_eq!(stopped, Stopped::Gone);
    assert_eq!((text.as_str(), ended), ("last words\n", Ended::Code(7)));
}

/// Its child has a session of its own and ignores everything.
const STUBBORN: &str = "trap '' INT TERM HUP; \
     (setsid sh -c 'while :; do echo x >>\"$TMPDIR/beat\"; sleep 0.01; done' &); \
     echo ready; while :; do sleep 0.1; done";

async fn stubborn(fake: &Fake) -> Piped {
    let piped = begin(fake, STUBBORN, Vec::new());
    assert_eq!(piped.read().await.as_deref(), Some(&b"ready\n"[..]));
    wait_until(|| fake.temp.join("beat").exists()).await;
    piped
}

async fn nothing_beats(fake: &Fake) {
    let size = || fs::metadata(fake.temp.join("beat")).expect("it ran").len();
    let before = size();
    sleep(Duration::from_millis(200)).await;
    assert_eq!(size(), before);
}

#[tokio::test]
async fn who_does_not_want_to_end_has_ten_seconds() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let piped = stubborn(&fake).await;
    let begun = Instant::now();
    assert_eq!(piped.stop().await, Stopped::Gone);
    let took = begun.elapsed().as_secs();
    assert!((10..15).contains(&took), "{took}");
    nothing_beats(&fake).await;
}

#[tokio::test]
async fn it_can_be_ended_at_once() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    for is_dropped in [false, true] {
        let _ = fs::remove_file(fake.temp.join("beat"));
        let piped = stubborn(&fake).await;
        let begun = Instant::now();
        if is_dropped {
            drop(piped);
            // It ends in the background.
            sleep(Duration::from_secs(2)).await;
        } else {
            piped.end_now();
            assert_eq!(piped.stop().await, Stopped::Gone);
        }
        assert!(begun.elapsed() < Duration::from_secs(5));
        nothing_beats(&fake).await;
    }
}

#[tokio::test]
async fn only_the_last_errors_are_kept() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = "head -c 5000000 /dev/zero | tr '\\0' x >&2; echo >&2; echo last >&2";
    let (_, errors, ended) = finish(&begin(&fake, script, Vec::new())).await;
    assert_eq!((errors.as_str(), ended), ("last\n", Ended::Code(0)));
}

/// There is no way to run something without a sandbox and unwatched.
#[tokio::test]
async fn nothing_but_an_agent_gets_pipes() {
    let shell = Shell::new();
    let error = start_piped(shell.launch("touch started"), Vec::new()).err();
    assert!(matches!(error, Some(StartError::Unsafe(_))), "{error:?}");
    assert!(!shell.path("started").exists());
}

#[tokio::test]
async fn all_that_runs_can_be_found_by_its_mark() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let piped = begin(&fake, "env; exec sleep 1000", Vec::new());
    let text = piped.read().await.expect("the variables");
    let text = String::from_utf8_lossy(&text).into_owned();
    let mark = text
        .lines()
        .find(|line| line.starts_with("CRUISECTL_SESSION="));
    let mark = mark.expect("a mark").to_string();
    assert!(!with_variable(&mark).is_empty());
    piped.end_now();
    assert_eq!(piped.stop().await, Stopped::Gone);
    assert!(with_variable(&mark).is_empty());
}
