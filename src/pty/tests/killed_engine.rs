//! What becomes of a program if the engine is killed while it starts it.
//!
//! This test program plays the engine in a second process, which runs only the
//! first test here.

use std::env;
use std::fs;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use tokio::runtime::Builder;

use super::super::sandbox::WITH_LIMIT;
use super::super::*;
use super::fake::{Fake, Other, has_sandbox, temp_dir, with_variable, write};

/// What the played engine starts.
const PART: &str = "PLAYED_PART";
/// Everything that it starts has this in a variable of its own.
const MARK: &str = "PLAYED_MARK";
/// After the first sign of the program, in milliseconds.
const MOMENTS: [u64; 5] = [0, 2, 5, 10, 20];
const SLEEP: &str = "exec sleep 1000";

/// Does nothing if nobody plays.
#[test]
fn a_played_engine_starts_something() {
    let (Ok(part), Ok(mark)) = (env::var(PART), env::var(MARK)) else {
        return;
    };
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.expect("a runtime").block_on(async {
        let fake = Fake::new();
        let mut launch = fake.launch(SLEEP, fake.agent());
        launch.env.push(("LC_NAME".into(), mark.clone()));
        if part == "terminal" {
            let running = start(launch).expect("should start");
            running.wait().await;
        } else if part == "question" {
            let mut question = fake.question("sh", &["-c", SLEEP]);
            question.env.push(("LC_NAME".into(), mark));
            let _ = ask(question).await;
        } else {
            if part == "group" {
                for name in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
                    let value = env::var(name).ok();
                    launch.env.extend(value.map(|value| (name.into(), value)));
                }
            }
            let piped = start_piped(launch, Vec::new()).expect("should start");
            piped.wait().await;
        }
    });
}

/// Ends what is left, also if the test fails.
struct Marked(String);

impl Marked {
    fn all(&self) -> Vec<u32> {
        with_variable(&format!("LC_NAME={}", self.0))
    }
}

impl Drop for Marked {
    fn drop(&mut self) {
        for id in self.all() {
            let id = i32::try_from(id).ok().and_then(Pid::from_raw);
            let _ = id.map(|id| kill_process(id, Signal::KILL));
        }
    }
}

/// Whether one of the children of this process has the mark. A look at all
/// processes would take too long.
fn has_begun(engine: &Child, mark: &str) -> bool {
    let folder = format!("/proc/{}/task", engine.id());
    let threads = fs::read_dir(folder).into_iter().flatten().flatten();
    let mark = format!("LC_NAME={mark}");
    threads.into_iter().any(|thread| {
        let children = fs::read_to_string(thread.path().join("children")).unwrap_or_default();
        children.split_whitespace().any(|id| {
            let all = fs::read(format!("/proc/{id}/environ")).unwrap_or_default();
            all.split(|byte| *byte == 0)
                .any(|one| one == mark.as_bytes())
        })
    })
}

/// Whether nothing is left if the engine is killed at this moment of the start.
fn ends_with_the_engine(part: &str, moment: Duration) -> bool {
    let folder = temp_dir();
    let mark = Marked(folder.path().display().to_string());
    let mut engine = Command::new(env::current_exe().expect("this program"));
    let test = "pty::tests::killed_engine::a_played_engine_starts_something";
    engine.args(["--exact", test]);
    engine.env(PART, part).env(MARK, &mark.0);
    engine.env("TMPDIR", folder.path());
    engine.stdout(Stdio::null()).stderr(Stdio::null());
    let mut engine = Other(engine.spawn().expect("should start"));
    let begun = Instant::now();
    while !has_begun(&engine.0, &mark.0) {
        assert!(begun.elapsed() < Duration::from_secs(60), "it never starts");
    }
    thread::sleep(moment);
    engine.0.kill().expect("should kill");
    engine.0.wait().expect("should end");
    // One that goes on has no variables for a moment, whenever it becomes the next
    // program.
    thread::sleep(Duration::from_secs(1));
    let ended = Instant::now();
    while !mark.all().is_empty() {
        if ended.elapsed() > Duration::from_secs(5) {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
    true
}

fn left_after(part: &'static str) -> Vec<u64> {
    if !has_sandbox() {
        return Vec::new();
    }
    let tries = MOMENTS.map(|moment| {
        let play = move || ends_with_the_engine(part, Duration::from_millis(moment));
        (moment, thread::spawn(play))
    });
    let results = tries.map(|(moment, play)| (moment, play.join().expect("a result")));
    let left = results.into_iter().filter(|(_, has_ended)| !has_ended);
    left.map(|(moment, _)| moment).collect()
}

#[test]
fn an_agent_with_pipes_never_outlives_a_killed_engine() {
    assert!(left_after("pipes").is_empty());
}

/// It asks systemd first, which takes longer.
#[test]
fn an_agent_in_a_group_never_outlives_a_killed_engine() {
    assert!(left_after("group").is_empty());
}

#[test]
fn an_agent_in_a_terminal_never_outlives_a_killed_engine() {
    assert!(left_after("terminal").is_empty());
}

#[test]
fn a_question_never_outlives_a_killed_engine() {
    assert!(left_after("question").is_empty());
}

/// Runs the last steps before a start without a sandbox. This many filters are
/// what the first process seems to have, and we seem to have two.
fn last_steps(filters: &str, is_engine_there: bool) -> (String, Duration) {
    let folder = temp_dir();
    for (process, filters) in [("1", filters), ("self", "2")] {
        let text = format!("Name:\tmade up\nSeccomp_filters:\t{filters}\n");
        write(&folder.path().join(process).join("status"), &text);
    }
    let made_up = format!("{}/", folder.path().display());
    let script = WITH_LIMIT.replace("/proc/", &made_up);
    let mut bash = Command::new("/bin/bash");
    bash.args([
        "-c",
        &format!("exec 4<&0\n{script}"),
        "bash",
        "echo",
        "it runs",
    ]);
    let (line, engine) = std::io::pipe().expect("a pipe");
    // Closed before the start, or bash could be quicker.
    let engine = is_engine_there.then_some(engine);
    let begun = Instant::now();
    let output = bash.stdin(line).output().expect("should run");
    drop(engine);
    let said = [output.stdout, output.stderr].concat();
    (String::from_utf8(said).expect("text"), begun.elapsed())
}

#[test]
fn nothing_starts_before_all_is_tied_to_the_engine() {
    let quick = Duration::from_secs(4);
    let (said, took) = last_steps("2", true);
    assert!(said == "it runs\n" && took < quick, "{said}");
    for filters in ["1", "2"] {
        let (said, took) = last_steps(filters, false);
        assert!(said.is_empty() && took < quick, "{said}");
    }
    // It doesn't wait for ever, and it says why nothing starts.
    let (said, took) = last_steps("1", true);
    assert!(
        said.contains("not ready in time") && !said.contains("it runs"),
        "{said}"
    );
    assert!(took >= quick && took < Duration::from_secs(60));
}
