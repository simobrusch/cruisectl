//! What becomes of a program if the engine is killed while it starts it.
//!
//! This test program plays the engine in a second process, which runs only the
//! first test here.

use std::env;
use std::fs;
use std::io::{PipeReader, PipeWriter, Read, Write, pipe};
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use tokio::runtime::Builder;

use super::super::go_ahead::WITH_LIMIT;
use super::super::starter;
use super::super::*;
use super::fake::{Fake, Other, has_sandbox, temp_dir, with_variable, write};

/// What the played engine starts.
const PART: &str = "PLAYED_PART";
/// Everything that it starts has this in a variable of its own.
const MARK: &str = "PLAYED_MARK";
/// How long after the start only the thread ends that started it, in microseconds.
const LOSS: &str = "PLAYED_LOSS";
/// How many more threads the engine has.
const THREADS: &str = "PLAYED_THREADS";
/// After the first sign of the program, in milliseconds.
const MOMENTS: [u64; 5] = [0, 2, 5, 10, 20];
/// The same for a group. It asks systemd first, which takes longer.
const LATER_MOMENTS: [u64; 10] = [0, 5, 10, 20, 40, 60, 90, 120, 160, 200];
const SLEEP: &str = "exec sleep 1000";

/// Does nothing if nobody plays.
#[test]
fn a_played_engine_starts_something() {
    let (Ok(part), Ok(mark)) = (env::var(PART), env::var(MARK)) else {
        return;
    };
    let number = |name| env::var(name).ok().and_then(|text| text.parse().ok());
    for _ in 0..number(THREADS).unwrap_or_default() {
        let small = thread::Builder::new().stack_size(64 * 1024);
        small.spawn(thread::park).expect("a thread");
    }
    let lose_starter = || {
        if let Some(moment) = number(LOSS) {
            thread::sleep(Duration::from_micros(moment));
            starter::end();
            write(&Path::new(&mark).join("lost"), "");
            // Nothing here notices what becomes of the program: a killed engine
            // can't tidy up either.
            thread::sleep(Duration::from_secs(1000));
        }
    };
    let runtime = Builder::new_current_thread().enable_all().build();
    runtime.expect("a runtime").block_on(async {
        let fake = Fake::new();
        let hosts: &[&str] = if part == "network" {
            &["api.example.com"]
        } else {
            &[]
        };
        let mut launch = fake.launch(SLEEP, fake.agent_with(hosts, None));
        launch.env.push(("LC_NAME".into(), mark.clone()));
        if part == "terminal" {
            let running = start(launch).expect("should start");
            lose_starter();
            running.wait().await;
        } else if part == "question" {
            let mut question = fake.question("sh", &["-c", SLEEP]);
            question.env.push(("LC_NAME".into(), mark.clone()));
            let asked = tokio::spawn(ask(question));
            tokio::task::yield_now().await;
            while !has_begun(process::id(), &mark) {}
            lose_starter();
            let _ = asked.await;
        } else {
            if part == "group" {
                for name in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
                    let value = env::var(name).ok();
                    launch.env.extend(value.map(|value| (name.into(), value)));
                }
            }
            let piped = start_piped(launch, Vec::new()).expect("should start");
            lose_starter();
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

/// Whether one of the children of this engine has the mark. A look at all
/// processes would take too long.
fn has_begun(engine: u32, mark: &str) -> bool {
    let folder = format!("/proc/{engine}/task");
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

fn play(part: &str, folder: &Path, more: &[(&str, u64)]) -> Other {
    let mut engine = Command::new(env::current_exe().expect("this program"));
    let test = "pty::tests::killed_engine::a_played_engine_starts_something";
    engine.args(["--exact", test]);
    engine.env(PART, part).env(MARK, folder);
    engine.env("TMPDIR", folder);
    for (name, value) in more {
        engine.env(name, value.to_string());
    }
    engine.stdout(Stdio::null()).stderr(Stdio::null());
    Other(engine.spawn().expect("should start"))
}

fn wait_for(what: &str, is_true: impl Fn() -> bool) {
    let begun = Instant::now();
    while !is_true() {
        assert!(begun.elapsed() < Duration::from_secs(60), "{what}");
    }
}

/// What still runs some seconds later. It should end long before.
///
/// The engine ends as well if a start has only got stuck: the inner process of
/// `bwrap` waits for the outer one, which is gone, and never starts anything. The
/// next engine has to end that.
fn left(mark: &Marked, mut engine: Other) -> Vec<String> {
    // One that goes on has no variables for a moment, whenever it becomes the next
    // program.
    thread::sleep(Duration::from_secs(1));
    let ended = Instant::now();
    while !mark.all().is_empty() && ended.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(50));
    }
    let what = |id: &u32| {
        let get = |name| fs::read_to_string(format!("/proc/{id}/{name}")).unwrap_or_default();
        format!("{} in {}", get("comm").trim(), get("wchan"))
    };
    let all: Vec<_> = mark.all().iter().map(what).collect();
    if !matches!(&all[..], [one] if one.starts_with("bwrap ")) {
        return all;
    }
    engine.0.kill().expect("should kill");
    engine.0.wait().expect("should end");
    let ours = mark.all();
    let found = leftovers::left().into_iter();
    let found = found.filter(|one| ours.contains(&one.id.unsigned_abs()));
    found.for_each(|one| one.send(Signal::KILL));
    thread::sleep(Duration::from_secs(1));
    if mark.all().is_empty() {
        Vec::new()
    } else {
        all
    }
}

/// What is left if the engine is killed at this moment of the start.
fn left_by_a_killed_engine(part: &str, moment: Duration, threads: u64) -> Vec<String> {
    let folder = temp_dir();
    let mark = Marked(folder.path().display().to_string());
    let mut engine = play(part, folder.path(), &[(THREADS, threads)]);
    wait_for("it never starts", || has_begun(engine.0.id(), &mark.0));
    thread::sleep(moment);
    engine.0.kill().expect("should kill");
    engine.0.wait().expect("should end");
    left(&mark, engine)
}

/// The same if only the thread ends that started it.
fn left_without_the_starter(part: &str, moment: Duration) -> Vec<String> {
    let folder = temp_dir();
    let mark = Marked(folder.path().display().to_string());
    let moment = u64::try_from(moment.as_micros()).expect("a short time");
    let engine = play(part, folder.path(), &[(LOSS, moment)]);
    wait_for("it never starts", || folder.path().join("lost").exists());
    left(&mark, engine)
}

/// Tries all moments at the same time, and tells after which of them what was left.
fn left_after(
    moments: impl IntoIterator<Item = Duration>,
    left: impl Fn(Duration) -> Vec<String> + Copy + Send + 'static,
) -> Vec<(Duration, Vec<String>)> {
    if !has_sandbox() {
        return Vec::new();
    }
    let moments = moments.into_iter();
    let tries: Vec<_> = moments
        .map(|moment| (moment, thread::spawn(move || left(moment))))
        .collect();
    let results = tries.into_iter();
    let results = results.map(|(moment, one)| (moment, one.join().expect("a result")));
    results.filter(|(_, left)| !left.is_empty()).collect()
}

fn is_never_left(part: &'static str, moments: &[u64]) {
    let moments = moments.iter().copied().map(Duration::from_millis);
    let left = left_after(moments, |moment| left_by_a_killed_engine(part, moment, 0));
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn an_agent_with_pipes_never_outlives_a_killed_engine() {
    is_never_left("pipes", &MOMENTS);
}

/// The way out is opened in between, which takes longer.
#[test]
fn an_agent_with_a_way_out_never_outlives_a_killed_engine() {
    is_never_left("network", &LATER_MOMENTS);
}

#[test]
fn an_agent_in_a_group_never_outlives_a_killed_engine() {
    is_never_left("group", &LATER_MOMENTS);
}

#[test]
fn an_agent_in_a_terminal_never_outlives_a_killed_engine() {
    is_never_left("terminal", &MOMENTS);
}

#[test]
fn a_question_never_outlives_a_killed_engine() {
    is_never_left("question", &MOMENTS);
}

/// The threads of a killed engine end one after the other, and `bwrap` hears only
/// of the end of one of them. With many, that takes long enough to see it.
#[test]
fn nothing_starts_while_the_threads_of_a_killed_engine_end() {
    let moments = (0..10).map(|moment| Duration::from_micros(moment * 500));
    let left = left_after(moments, |moment| {
        left_by_a_killed_engine("pipes", moment, 1000)
    });
    assert!(left.is_empty(), "{left:?}");
}

fn needs_its_starter(part: &'static str) {
    let moments = (0..20).map(|moment| Duration::from_micros(moment * 400));
    let left = left_after(moments, |moment| left_without_the_starter(part, moment));
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn an_agent_with_pipes_never_starts_without_its_starter() {
    needs_its_starter("pipes");
}

#[test]
fn an_agent_with_a_way_out_never_starts_without_its_starter() {
    needs_its_starter("network");
}

#[test]
fn an_agent_in_a_terminal_never_starts_without_its_starter() {
    needs_its_starter("terminal");
}

#[test]
fn a_question_never_starts_without_its_starter() {
    needs_its_starter("question");
}

/// Runs the last steps before a start without a sandbox. This many filters are
/// what the first process seems to have, and we seem to have two. `engine` gets its
/// ends of both pipes.
fn last_steps(
    filters: &str,
    engine: impl FnOnce(PipeReader, PipeWriter) + Send + 'static,
) -> (String, Duration) {
    let folder = temp_dir();
    for (process, filters) in [("1", filters), ("self", "2")] {
        let text = format!("Name:\tmade up\nSeccomp_filters:\t{filters}\n");
        write(&folder.path().join(process).join("status"), &text);
    }
    let made_up = format!("{}/", folder.path().display());
    let script = WITH_LIMIT.replace("/proc/", &made_up);
    // Nobody wants to wait that long here.
    let script = script.replace("-t 30 ", "-t 2 ");
    let script = format!("exec 4<&0 5>&1 >&2\n{script}");
    let (go, gives) = pipe().expect("a pipe");
    let (ready, says) = pipe().expect("a pipe");
    let mut bash = Command::new("/bin/bash");
    bash.args(["-c", &script, "bash", "0", "echo", "it runs"]);
    bash.stdin(go).stdout(says).stderr(Stdio::piped());
    let begun = Instant::now();
    let child = bash.spawn().expect("should run");
    // It holds the ends of the sandbox.
    drop(bash);
    let engine = thread::spawn(move || engine(ready, gives));
    let output = child.wait_with_output().expect("should end");
    let took = begun.elapsed();
    engine.join().expect("the engine");
    (String::from_utf8(output.stderr).expect("text"), took)
}

/// Whether the sandbox says that it is ready before it ends.
fn is_ready(mut ready: PipeReader) -> bool {
    let mut line = [0];
    ready.read(&mut line).expect("should read") == 1
}

const QUICK: Duration = Duration::from_millis(1500);

#[test]
fn nothing_starts_before_the_engine_says_so() {
    let (said, took) = last_steps("2", |ready, mut go| {
        assert!(is_ready(ready));
        go.write_all(b"\n").expect("should write");
    });
    assert!(said == "it runs\n" && took < QUICK, "{said}");

    // The engine lives and is silent.
    let (said, took) = last_steps("2", |ready, go| {
        assert!(is_ready(ready));
        thread::sleep(Duration::from_secs(4));
        drop(go);
    });
    assert!(said.contains("no go-ahead"), "{said}");
    assert!(!said.contains("it runs"), "{said}");
    assert!(took >= Duration::from_secs(2), "{took:?}");

    // The engine ends.
    let (said, took) = last_steps("2", |ready, go| {
        assert!(is_ready(ready));
        drop(go);
    });
    assert!(said.is_empty() && took < QUICK, "{said}");
}

#[test]
fn nothing_is_ready_before_it_is_tied_to_the_engine() {
    let (said, took) = last_steps("1", |ready, go| {
        assert!(!is_ready(ready));
        drop(go);
    });
    // It doesn't wait for ever, and it says why nothing starts.
    assert!(said.contains("not ready in time"), "{said}");
    assert!(!said.contains("it runs"), "{said}");
    assert!(took >= Duration::from_secs(4) && took < Duration::from_secs(60));

    // The engine ends, or answers before anybody asked.
    for answer in ["", "\n"] {
        let (said, took) = last_steps("1", move |ready, mut go| {
            go.write_all(answer.as_bytes()).expect("should write");
            drop(go);
            assert!(!is_ready(ready));
        });
        assert!(said.is_empty() && took < QUICK, "{said}");
    }
}
