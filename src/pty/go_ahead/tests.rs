use std::fs::File;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::channel;

use super::super::helper::id_of;
use super::super::network::{Internet, Network};
use super::*;

const SHORT: Duration = Duration::from_millis(300);

/// Plays a program that waits in the sandbox, with its ends of the pipes.
struct Waiting {
    child: Child,
    go: File,
    ready: File,
}

impl Waiting {
    /// Started by the lasting thread, as all programs.
    fn start(give: impl FnOnce(GoAhead, Pid) + Send + 'static) -> Self {
        let started = on_lasting_thread(|| {
            let child = Command::new("sleep").arg("1000").spawn().expect("sleep");
            let go_ahead = GoAhead::new(None).expect("pipes");
            let [go, ready] = go_ahead.paths();
            let go = File::open(go).expect("should open");
            let ready = File::options().write(true).open(ready);
            give(go_ahead, id_of(child.id()).expect("a number"));
            Self {
                child,
                go,
                ready: ready.expect("should open"),
            }
        });
        started.expect("should start")
    }

    fn usual() -> Self {
        Self::start(|go_ahead, id| go_ahead.give(id).expect("a thread"))
    }

    fn is_ready(&mut self) {
        self.ready.write_all(b"\n").expect("should write");
    }

    /// Nobody asks how it ended, so its number is still taken.
    fn end(&mut self) {
        self.child.kill().expect("should kill");
        let id = id_of(self.child.id()).expect("a number");
        while Process::of(id).is_some() {
            thread::yield_now();
        }
    }

    /// `None` if there is no answer yet, and otherwise what it says.
    fn answer(&mut self, patience: Duration) -> Option<Vec<u8>> {
        let patience = Timespec::try_from(patience).expect("a time");
        let mut go = [PollFd::new(&self.go, PollFlags::IN)];
        let count = poll(&mut go, Some(&patience)).expect("should look");
        (count > 0).then(|| {
            let mut said = Vec::new();
            self.go.read_to_end(&mut said).expect("should read");
            said
        })
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const LONG: Duration = Duration::from_secs(30);

/// Keeps the lasting thread busy until the result is called.
fn keep_busy() -> impl FnOnce() {
    let (free, is_free) = channel::<()>();
    let (tell, is_busy) = channel();
    let busy = thread::spawn(move || {
        on_lasting_thread(move || {
            tell.send(()).expect("should tell");
            is_free.recv()
        })
    });
    is_busy.recv().expect("it begins");
    move || {
        free.send(()).expect("should go on");
        let result = busy.join().expect("it ends");
        result.expect("it ran").expect("it was freed");
    }
}

#[test]
fn only_the_thread_that_started_it_answers() {
    let mut waiting = Waiting::usual();
    let free = keep_busy();
    waiting.is_ready();
    assert_eq!(waiting.answer(SHORT), None);
    free();
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b"\n"[..]));
}

#[test]
fn there_is_no_answer_before_it_is_ready() {
    let mut waiting = Waiting::usual();
    assert_eq!(waiting.answer(SHORT), None);
    waiting.is_ready();
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b"\n"[..]));
}

/// Whoever comes after it has not started the program.
#[test]
fn a_later_thread_does_not_answer() {
    let other = thread::current().id();
    let mut waiting = Waiting::start(move |go_ahead, id| {
        let program = Process::of(id).expect("it runs");
        let given = go_ahead.give_within(LONG, program, other);
        given.expect("a thread");
    });
    waiting.is_ready();
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b""[..]));
}

#[test]
fn a_program_that_has_ended_gets_no_answer() {
    let mut waiting = Waiting::usual();
    waiting.end();
    // Maybe nobody listens any more.
    let _ = waiting.ready.write_all(b"\n");
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b""[..]));

    // It was ready before.
    let mut waiting = Waiting::usual();
    let free = keep_busy();
    waiting.is_ready();
    assert_eq!(waiting.answer(SHORT), None);
    waiting.end();
    free();
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b""[..]));
}

#[test]
fn a_program_that_is_never_ready_is_ended() {
    let mut waiting = Waiting::start(|go_ahead, id| {
        let program = Process::of(id).expect("it runs");
        let given = go_ahead.give_within(SHORT, program, thread::current().id());
        given.expect("a thread");
    });
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b""[..]));
    let begun = Instant::now();
    while waiting.child.try_wait().expect("should look").is_none() {
        assert!(begun.elapsed() < LONG, "it goes on");
        thread::yield_now();
    }
    // Too late.
    waiting.ready.write_all(b"\n").expect_err("nobody listens");
}

/// The sandbox says that it is ready, but its sockets never came.
#[tokio::test]
async fn a_program_without_its_way_out_is_ended() {
    let mut waiting = Waiting::start(|mut go_ahead, id| {
        let network = Network {
            hosts: vec!["api.example.com".into()],
            local_port: None,
        };
        let way = WayOut::new(network, Arc::new(Internet), true).expect("sockets");
        let (way, open) = way.expect("something may be reached");
        // The way is open as long as this is there.
        std::mem::forget(open);
        go_ahead.way_out = Some(way);
        go_ahead.give(id).expect("a thread");
    });
    waiting.is_ready();
    assert_eq!(waiting.answer(LONG).as_deref(), Some(&b""[..]));
    let begun = Instant::now();
    while waiting.child.try_wait().expect("should look").is_none() {
        assert!(begun.elapsed() < LONG, "it goes on");
        thread::yield_now();
    }
}

#[test]
fn an_answer_goes_only_to_its_own_program() {
    let (mut one, mut other) = (Waiting::usual(), Waiting::usual());
    one.is_ready();
    assert_eq!(one.answer(LONG).as_deref(), Some(&b"\n"[..]));
    assert_eq!(other.answer(SHORT), None);
}
