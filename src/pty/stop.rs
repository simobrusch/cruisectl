//! Ends a program with all that belongs to it, and nothing else.

use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::Duration;

use rustix::process::Signal;
use tokio::process::Child;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::crew::Crew;
use super::helper::{id_of, watch_exit};
use super::network::Open;
use super::{AgentHome, Ended, Leftover, Stopped};

/// How long a killed process may take to disappear.
const LAST_WAIT: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(10);
/// How many pauses to wait before the next search for processes.
const PAUSES: usize = 10;
/// `bwrap` and shells add this to the number of the signal.
const BY_SIGNAL: i32 = 128;
const LAST_SIGNAL: i32 = 64;

/// How far a program is.
#[derive(Clone, Debug)]
pub(super) enum State {
    Runs,
    /// It has ended, but its children may not have.
    Over,
    /// Nothing more will happen.
    Done(Ended, Stopped),
}

impl State {
    pub fn is_over(&self) -> bool {
        !matches!(self, Self::Runs)
    }

    /// Waits until nothing more happens. Without an answer the runtime is
    /// ending: everything was killed, but nobody could look at the result.
    pub async fn done(state: &mut watch::Receiver<Self>) -> (Ended, Stopped) {
        let state = state.wait_for(|state| matches!(state, Self::Done(..)));
        if let Ok(state) = state.await
            && let Self::Done(ended, stopped) = &*state
        {
            return (*ended, stopped.clone());
        }
        let processes = Vec::new();
        (UNKNOWN, Stopped::Left { processes })
    }
}

/// What somebody wants of a program. More can follow less, but not the other
/// way round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Wish {
    Nothing,
    /// It may take its time to end.
    Stop,
    EndNow,
}

impl Wish {
    /// Unless somebody wished for more already.
    pub fn tell(self, wishes: &watch::Sender<Self>) {
        wishes.send_if_modified(|now| {
            let is_more = self > *now;
            *now = self.max(*now);
            is_more
        });
    }
}

/// Said of a program that could not be waited for.
const UNKNOWN: Ended = Ended::Signal(Signal::KILL.as_raw());

/// A program that leads a session of its own, with all that belongs to it.
pub(super) struct Session {
    child: Child,
    exit: oneshot::Receiver<()>,
    has_exited: bool,
    crew: Crew,
    /// It had its time to end by itself.
    is_ending: bool,
    is_done: bool,
    /// Its lock goes only when nothing can use it any more.
    home: Option<Box<AgentHome>>,
    /// So does its way out.
    open: Option<Open>,
}

impl Session {
    /// Needs a runtime.
    pub fn new(child: Child, crew: Crew) -> io::Result<Self> {
        let (sender, exit) = oneshot::channel();
        watch_exit(id_of(child.id().unwrap_or_default())?, move || {
            let _ = sender.send(());
        })?;
        Ok(Self {
            child,
            exit,
            has_exited: false,
            crew,
            is_ending: false,
            is_done: false,
            home: None,
            open: None,
        })
    }

    /// Holds the lock of this home and the way out until everything has ended.
    pub fn keep(mut self, home: Option<Box<AgentHome>>, open: Option<Open>) -> Self {
        (self.home, self.open) = (home, open);
        self
    }

    /// Waits for the end of the program or for the wish to stop it. If nobody
    /// can wish any more, it is ended at once.
    pub async fn watch(mut self, mut wish: watch::Receiver<Wish>, says: watch::Sender<State>) {
        let has_time = tokio::select! {
            () = self.exited() => {
                says.send_replace(State::Over);
                true
            }
            wished = wish.changed() => wished.is_ok(),
        };
        self.crew.look().await;
        // It would do more if it was asked. A shell still has to tell its jobs.
        let has_no_time = !has_time || *wish.borrow() == Wish::EndNow;
        if !(has_no_time && self.crew.is_sandbox()) {
            self.crew.ask_to_end();
        }
        let patience = self.crew.patience();
        if has_time {
            tokio::select! {
                _ = timeout(patience, self.quiet()) => {}
                () = no_time_left(&mut wish) => {}
            }
        }
        says.send_replace(State::Over);
        let (ended, left) = self.end().await;
        let stopped = if left.is_empty() {
            Stopped::Gone
        } else {
            tracing::warn!("{} stopped processes have not ended", left.len());
            Stopped::Left { processes: left }
        };
        says.send_replace(State::Done(ended, stopped));
    }

    /// Waits for the end of the program. Its number stays taken, so that its
    /// session can still be searched.
    async fn exited(&mut self) {
        if !self.has_exited {
            // An error means the same: nobody watches it any more.
            let _ = (&mut self.exit).await;
            self.has_exited = true;
        }
    }

    /// Waits until everyone has ended by itself. A sandbox ends with its first
    /// program.
    async fn quiet(&mut self) {
        self.exited().await;
        while !self.crew.is_sandbox() {
            self.crew.look().await;
            if self.crew.left().is_empty() {
                break;
            }
            self.pause().await;
        }
    }

    /// Waits a moment, or until all that are known have ended.
    async fn pause(&self) {
        for _ in 0..PAUSES {
            if self.crew.left().is_empty() {
                break;
            }
            sleep(PAUSE).await;
        }
    }

    /// Ends what is left, and says who could not be ended.
    async fn end(&mut self) -> (Ended, Vec<Leftover>) {
        self.is_ending = true;
        let mut last = None;
        loop {
            // On a busy computer this can take long. The time only counts from the
            // first kill, or else it could be over before anything was killed.
            self.crew.look().await;
            // A search that finds nothing is the last one.
            if self.crew.left().is_empty() {
                break;
            }
            self.kill();
            let last = *last.get_or_insert_with(|| Instant::now() + LAST_WAIT);
            self.pause().await;
            if Instant::now() >= last {
                break;
            }
        }
        // The program itself ends even if it looks detached, or can't be found.
        // Dropping it does the same, but only after the wait.
        self.kill();
        let last = last.unwrap_or_else(|| Instant::now() + LAST_WAIT);
        let _ = timeout_at(last, self.exited()).await;
        // Its number is free for others from here on.
        let status = if self.has_exited {
            self.child.wait().await.ok()
        } else {
            None
        };
        self.is_done = true;
        let is_sandbox = self.crew.is_sandbox();
        let ended = status.map_or(UNKNOWN, |status| how(status, is_sandbox));
        (ended, self.crew.names_of_left())
    }

    fn kill(&mut self) {
        // Does nothing once we have waited for it.
        let _ = self.child.start_kill();
        self.crew.kill();
    }
}

/// For a runtime that ends in the middle. A shell that still has time is not
/// killed, since it may want to save something. But its jobs have to hear of the
/// end from us: bash only tells them if the signal reaches it before the end of
/// its input does.
impl Drop for Session {
    fn drop(&mut self) {
        if self.is_done {
            return;
        }
        // Only does something for a shell.
        self.crew.look_at_once();
        if self.crew.is_sandbox() || self.is_ending {
            self.kill();
        } else {
            self.crew.ask_to_end();
        }
    }
}

/// Waits until it has to end now, or nobody can wish any more.
async fn no_time_left(wish: &mut watch::Receiver<Wish>) {
    let _ = wish.wait_for(|wish| *wish == Wish::EndNow).await;
}

fn how(status: ExitStatus, in_bwrap: bool) -> Ended {
    if let Some(signal) = status.signal() {
        return Ended::Signal(signal);
    }
    let code = status.code().unwrap_or_default();
    let signal = code - BY_SIGNAL;
    if in_bwrap && (1..=LAST_SIGNAL).contains(&signal) {
        return Ended::Signal(signal);
    }
    Ended::Code(code)
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;
    use std::sync::mpsc::{Sender, channel};
    use std::thread;

    use rustix::process::Pid;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;
    use tokio::runtime::Builder;
    use tokio::task::spawn_blocking;

    use super::*;
    use crate::family::{Process, Started};

    /// A shell with a child, of which neither ends when it is hung up.
    struct Stubborn {
        session: Session,
        all: Started,
    }

    impl Stubborn {
        async fn start() -> Self {
            // It has this instead of a terminal, or else it would look detached.
            let terminal = "/dev/null";
            let script = "trap '' HUP; sleep 1000 & echo $!; wait";
            let mut command = Command::new("setsid");
            command.args(["sh", "-c", script]).stdin(Stdio::null());
            let mut child = command.stdout(Stdio::piped()).spawn().expect("start");
            let id = id_of(child.id().expect("it runs")).expect("an id");
            let mut line = String::new();
            let output = child.stdout.take().expect("an output");
            let mut output = BufReader::new(output);
            output.read_line(&mut line).await.expect("read");
            let other = Pid::from_raw(line.trim().parse().expect("a number"));
            let all = [Some(id), other].map(|id| Process::of(id.expect("an id")));
            let all = Started(all.map(|one| one.expect("it runs")).into());
            let mut crew = Crew::in_terminal(id, terminal.into(), Process::send);
            crew.look().await;
            assert_eq!(crew.left().len(), 2);
            let session = Session::new(child, crew).expect("a thread");
            Self { session, all }
        }
    }

    /// Runs this where a search only gets a thread once the sender is gone, as
    /// on a very busy computer.
    fn while_busy<F: Future>(work: impl FnOnce(Stubborn, Sender<()>) -> F) -> F::Output {
        let mut runtime = Builder::new_current_thread();
        let runtime = runtime.enable_all().max_blocking_threads(1).build();
        runtime.expect("a runtime").block_on(async {
            let shell = Stubborn::start().await;
            let (release, held) = channel::<()>();
            spawn_blocking(move || held.recv());
            work(shell, release).await
        })
    }

    #[test]
    fn a_program_ends_even_if_the_search_for_it_takes_long() {
        while_busy(|mut shell, release| async move {
            thread::spawn(move || {
                thread::sleep(LAST_WAIT + Duration::from_secs(1));
                drop(release);
            });

            let (ended, left) = shell.session.end().await;

            assert_eq!((ended, left), (Ended::Signal(9), Vec::new()));
            assert!(shell.all.is_gone());
        });
    }

    /// It had its time to save something.
    #[test]
    fn a_program_that_is_being_ended_is_killed_if_the_runtime_ends() {
        while_busy(|mut shell, release| async move {
            let _release = release;
            let ending = shell.session.end();
            assert!(timeout(Duration::from_millis(50), ending).await.is_err());

            drop(shell.session);

            let gone = async {
                while !shell.all.is_gone() {
                    sleep(PAUSE).await;
                }
            };
            timeout(Duration::from_secs(20), gone).await.expect("gone");
        });
    }
}
