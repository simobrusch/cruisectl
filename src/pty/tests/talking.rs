//! Reading, writing and resizing.

use std::time::{Duration, Instant};

use super::super::*;
use super::fake::{PATIENCE, Shell, finish, read_until};

#[tokio::test]
async fn output_and_exit_code_arrive() {
    let shell = Shell::new();
    let running = shell.start("echo hello; exit 7");
    let (text, ended) = finish(&running).await;
    assert_eq!((text.as_str(), ended), ("hello\r\n", Ended::Code(7)));
    assert_eq!(running.read().await, None, "still the end");
}

#[tokio::test]
async fn it_starts_in_its_folder() {
    let shell = Shell::new();
    let (text, _) = finish(&shell.start("pwd -P")).await;
    let folder = shell.folder.path().canonicalize().expect("a path");
    assert_eq!(text.trim_end(), folder.display().to_string());
    // Tests start in the folder of this package.
    let mut launch = shell.launch("[ -e family.rs ] && echo there");
    launch.folder = "src".into();
    let running = start(launch).expect("should start");
    assert_eq!(finish(&running).await.0, "there\r\n");
}

#[tokio::test]
async fn a_signal_is_told_from_a_code() {
    let shell = Shell::new();
    let (_, ended) = finish(&shell.start("kill -s KILL $$")).await;
    assert_eq!(ended, Ended::Signal(9));
}

#[tokio::test]
async fn everything_before_the_end_is_read() {
    let shell = Shell::new();
    let running = shell.start("seq 1 1000");
    // The program is long gone when somebody reads.
    running.wait().await;
    let first = running.read().await.expect("some text");
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (rest, _) = finish(&running).await;
    let text = String::from_utf8(first).expect("text") + &rest;
    let lines: Vec<_> = text.lines().collect();
    assert_eq!((lines.len(), lines.last()), (1000, Some(&"1000")));
}

#[tokio::test]
async fn the_program_can_be_typed_to() {
    let shell = Shell::new();
    let running = shell.start("read -r line; echo \"got $line\"");
    running.write(b"some words\r").expect("should write");
    let (text, _) = finish(&running).await;
    assert!(text.contains("got some words"), "{text:?}");
    assert_eq!(running.write(b"x"), Err(WriteError::Ended));
}

#[tokio::test]
async fn it_has_a_terminal_with_job_control() {
    let shell = Shell::new();
    let running = shell.start("set -m; stty size; tty; sleep 1000 & jobs; kill %1");
    let (text, _) = finish(&running).await;
    assert!(text.contains("24 80"), "{text:?}");
    assert!(text.contains("/dev/pts/"), "{text:?}");
    assert!(text.contains("Running"), "{text:?}");
}

#[tokio::test]
async fn the_program_hears_about_a_new_size() {
    let shell = Shell::new();
    let script = "trap 'stty size; exit' WINCH; echo ready; while :; do sleep 0.01; done";
    let running = shell.start(script);
    read_until(&running, "ready").await;
    let size = Size {
        rows: 50,
        columns: 120,
    };
    running.resize(size).expect("should resize");
    read_until(&running, "50 120").await;
}

#[tokio::test]
async fn a_size_of_nothing_is_not_handed_on() {
    let shell = Shell::new();
    let mut launch = shell.launch("stty size");
    launch.size = Size {
        rows: 0,
        columns: 0,
    };
    let running = start(launch).expect("should start");
    assert_eq!(finish(&running).await.0, "1 1\r\n");
}

#[tokio::test]
async fn a_program_that_does_not_read_blocks_nobody() {
    let shell = Shell::new();
    let running = shell.start("stty raw -echo; echo ready; exec sleep 1000");
    read_until(&running, "ready").await;
    let piece = vec![b'a'; 256 * 1024];
    let start = Instant::now();
    for _ in 0..4 {
        running.write(&piece).expect("fits");
    }
    assert_eq!(running.write(&piece), Err(WriteError::Full));
    // The one that writes is stuck by now, or will be.
    let size = Size {
        rows: 5,
        columns: 5,
    };
    running.resize(size).expect("should resize");
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(running.stop().await, Stopped::Gone);
}

#[tokio::test]
async fn a_large_text_arrives_while_the_program_answers() {
    let shell = Shell::new();
    let running = shell.start("stty raw -echo; echo ready; head -c 300000 | tee /dev/tty | wc -c");
    read_until(&running, "ready").await;
    running.write(&vec![b'a'; 300_000]).expect("fits");
    let (text, _) = finish(&running).await;
    assert_eq!(text.matches('a').count(), 300_000);
    assert!(text.contains("300000"));
}

#[tokio::test]
async fn a_child_that_keeps_the_terminal_does_not_delay_the_end() {
    let shell = Shell::new();
    let running = shell.start("(trap '' HUP; while :; do echo more; done) & sleep 0.1");
    let start = Instant::now();
    let (_, ended) = finish(&running).await;
    assert_eq!(ended, Ended::Code(0));
    assert!(start.elapsed() < PATIENCE / 3);
}

#[tokio::test]
async fn a_piece_is_not_lost_when_reading_is_given_up() {
    let shell = Shell::new();
    let running = shell.start("for i in 1 2 3 4 5 6 7 8 9; do echo $i; sleep 0.02; done");
    let mut text = Vec::new();
    loop {
        tokio::select! {
            piece = running.read() => match piece {
                Some(piece) => text.extend(piece),
                None => break,
            },
            () = tokio::time::sleep(Duration::from_millis(3)) => {}
        }
    }
    let lines = String::from_utf8(text).expect("text");
    assert_eq!(lines.lines().collect::<String>(), "123456789");
}

#[tokio::test]
async fn only_variables_on_our_list_are_passed() {
    let shell = Shell::new();
    let mut launch = shell.launch("env");
    let more = [
        ("TERM", "outer"),
        ("TERM_PROGRAM", "outer"),
        ("TMUX", "outer"),
        ("KITTY_WINDOW_ID", "outer"),
        ("GH_TOKEN", "outer"),
        ("LD_PRELOAD", "outer"),
        ("CRUISECTL_JIRA_TOKEN", "outer"),
        ("EDITOR", "vim"),
        ("SSH_AUTH_SOCK", "/made/up"),
    ];
    let more = more.map(|(name, value)| (name.to_string(), value.to_string()));
    launch.env.extend(more);
    let running = start(launch).expect("should start");
    let (text, _) = finish(&running).await;
    assert!(!text.contains("outer"), "{text}");
    for line in [
        "TERM=xterm-256color",
        "COLORTERM=truecolor",
        "TERM_PROGRAM=cruisectl",
        "EDITOR=vim",
        "SSH_AUTH_SOCK=/made/up",
    ] {
        assert!(text.lines().any(|one| one == line), "{line} in {text}");
    }
}

#[tokio::test]
async fn no_other_child_gets_our_side_of_a_terminal() {
    let shell = Shell::new();
    let first = shell.start("echo ready; exec sleep 1000");
    read_until(&first, "ready").await;

    let list = "ls -l /proc/self/fd";
    let (inside, _) = finish(&shell.start(list)).await;
    let mut other = std::process::Command::new("/bin/sh");
    let output = other.args(["-c", list]).output();
    let outside = output.expect("should run").stdout;
    let outside = String::from_utf8(outside).expect("text");

    assert_eq!(first.stop().await, Stopped::Gone);
    for text in [inside, outside] {
        assert!(text.contains("/proc/"), "{text}");
        assert!(!text.contains("ptmx"), "{text}");
    }
}
