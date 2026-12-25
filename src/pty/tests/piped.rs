//! Agents without a terminal.

use std::fs;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

use tokio::time::{sleep, timeout};

use super::super::*;
use super::fake::{
    Fake, PATIENCE, Shell, has_memory_limit, has_sandbox, script, wait_until, with_variable,
};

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

/// Everything up to this line. It may come in many pieces.
async fn until(piped: &Piped, last: &str) -> String {
    let reading = async {
        let mut all = Vec::new();
        loop {
            all.extend(piped.read().await.expect("more of it"));
            let text = String::from_utf8_lossy(&all);
            if text.ends_with(&format!("\n{last}\n")) {
                return text.into_owned();
            }
        }
    };
    timeout(PATIENCE, reading).await.expect("the last line")
}

#[tokio::test]
async fn all_that_runs_can_be_found_by_its_mark() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let piped = begin(
        &fake,
        "echo first; sleep 0.2; env; echo over; exec sleep 1000",
        Vec::new(),
    );
    let text = until(&piped, "over").await;
    let is_mark = |line: &&str| line.starts_with("CRUISECTL_SESSION=");
    let mark = text.lines().find(is_mark).expect("a mark").to_string();
    assert!(!with_variable(&mark).is_empty());
    piped.end_now();
    assert_eq!(piped.stop().await, Stopped::Gone);
    assert!(with_variable(&mark).is_empty());
}

/// An agent could leave a program with this name for the next one.
#[tokio::test]
async fn no_program_comes_from_where_an_agent_can_write() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let good = fake.root.join("good");
    script(&good.join("tool"), "#!/bin/sh\necho \"good $PATH\"");
    let link = fake.root.join("link");
    symlink(&fake.folder, &link).expect("link");
    let mut folders = vec![fake.folder.join("bin"), link.join("bin")];
    folders.extend([fake.temp.clone(), fake.login.clone(), fake.git.clone()]);
    for folder in &folders {
        script(&folder.join("tool"), "#!/bin/sh\necho \"bad $PATH\"");
    }
    folders.extend([good.clone(), "/usr/bin".into()]);
    let path = std::env::join_paths(&folders).expect("no colon");
    let mut launch = fake.launch("", with_login(&fake));
    launch.program = "tool".into();
    launch.args = Vec::new();
    launch.env[1].1 = path.into_string().expect("text");
    let piped = start_piped(launch, Vec::new()).expect("should start");
    let (output, _, _) = finish(&piped).await;
    let expected = format!("good {}:/usr/bin\n", good.display());
    // Without the paths in the message.
    assert!(output.lines().eq(expected.lines()));
}

fn with_login(fake: &Fake) -> Limits {
    let mut limits = fake.agent();
    if let Limits::Agent { home, .. } = &mut limits {
        *home = Some(Box::new(AgentHome::new(fake.login.clone())));
    }
    limits
}

#[tokio::test]
async fn only_the_real_settings_of_a_language_pass() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut launch = fake.launch("env", fake.agent());
    for name in ["LC_TIME", "LC_MY_KEY", "LC_"] {
        launch.env.push((name.into(), "made up".into()));
    }
    let piped = start_piped(launch, Vec::new()).expect("should start");
    let (output, _, _) = finish(&piped).await;
    assert!(output.contains("LC_TIME=made up") && output.contains("LC_ALL=C"));
    assert!(
        !output.contains("LC_MY_KEY") && !output.contains("LC_="),
        "{output}"
    );
}

/// Where systemd can limit the memory, the agent runs in a group of its own and
/// doesn't learn the way to systemd.
#[tokio::test]
async fn the_memory_is_limited_where_that_works() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = "x=whole; echo \"${x}\"; env; echo over; exec sleep 1000";
    let mut launch = fake.launch(script, fake.agent());
    for name in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        let value = std::env::var(name).ok();
        launch.env.extend(value.map(|value| (name.into(), value)));
    }
    let piped = start_piped(launch, Vec::new()).expect("should start");
    let text = until(&piped, "over").await;
    assert!(text.starts_with("whole\n"));
    assert!(!text.contains("XDG_RUNTIME_DIR") && !text.contains("DBUS_"));
    // Says so if there is none.
    has_memory_limit(piped.has_memory_limit());
    assert_eq!(piped.stop().await, Stopped::Gone);
}

/// A program can make the pipe larger than it usually is, as `head` does on some
/// systems. What is in there when it ends is still its last words.
#[tokio::test]
async fn whoever_reads_slowly_gets_everything_of_a_large_pipe() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let set_size = "fcntl(STDOUT, 1031, 1048576) or die";
    let script = format!("exec perl -e '{set_size}; print \"a\" x 1000000'");
    let piped = begin(&fake, &script, Vec::new());
    let ended = timeout(PATIENCE, piped.wait()).await;
    assert_eq!(ended, Ok(Ended::Code(0)));

    let first = piped.read().await.expect("a piece").len();
    sleep(Duration::from_millis(300)).await;

    let (rest, _, _) = finish(&piped).await;
    assert_eq!(first + rest.len(), 1_000_000);
}

/// Whoever waits for another program would go on if that one ended first.
#[tokio::test]
async fn nothing_goes_on_while_all_are_ended() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = "trap '' INT; for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
            (sleep 1000; echo $n >made) &
        done; echo begun; wait";
    for _ in 0..15 {
        let piped = begin(&fake, script, Vec::new());
        assert_eq!(piped.read().await.as_deref(), Some(&b"begun\n"[..]));
        piped.end_now();
        assert_eq!(timeout(PATIENCE, piped.stop()).await, Ok(Stopped::Gone));
        assert!(!fake.folder.join("made").exists());
    }
}

/// Each of these goes on as soon as its child stands still.
#[tokio::test]
async fn nobody_sees_that_another_one_is_frozen() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    // 2 asks for children that were stopped as well.
    let script = r#"exec perl -e '$| = 1; $SIG{INT} = "IGNORE";
        for (1 .. 20) {
            next if fork;
            my $child = fork; exec "sleep", 1000 if !$child;
            waitpid($child, 2); open(F, ">", "made"); exit;
        }
        print "begun\n"; sleep 1000'"#;
    for _ in 0..30 {
        let piped = begin(&fake, script, Vec::new());
        assert_eq!(piped.read().await.as_deref(), Some(&b"begun\n"[..]));
        piped.end_now();
        assert_eq!(timeout(PATIENCE, piped.stop()).await, Ok(Stopped::Gone));
        assert!(!fake.folder.join("made").exists());
    }
}

#[tokio::test]
async fn who_is_ended_at_once_is_not_asked() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let script = "trap 'echo bad >made' INT; echo begun; while :; do sleep 1000; done";
    for is_dropped in [false, true] {
        let piped = begin(&fake, script, Vec::new());
        assert_eq!(piped.read().await.as_deref(), Some(&b"begun\n"[..]));
        if is_dropped {
            drop(piped);
            let mark = format!("TMPDIR={}", fake.temp.display());
            wait_until(|| with_variable(&mark).is_empty()).await;
        } else {
            piped.end_now();
            assert_eq!(timeout(PATIENCE, piped.stop()).await, Ok(Stopped::Gone));
        }
        assert!(!fake.folder.join("made").exists(), "{is_dropped}");
    }
}
