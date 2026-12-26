//! Ends a program with all that belongs to it, and nothing else.

use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::Duration;

use rustix::process::Signal;
use tokio::process::Child;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

use super::crew::Crew;
use super::helper::{id_of, watch_exit};
use super::network::Open;
use super::{AgentHome, Ended, Stopped};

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
    /// Whether it had its time to end by itself.
    is_ending: bool,
    /// What somebody wants of it.
    wish: Option<watch::Receiver<Wish>>,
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
            wish: None,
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
        self.wish = Some(wish.clone());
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
        let (ended, stopped) = self.end().await;
        if let Stopped::Left { processes } = &stopped {
            let known = processes.len();
            tracing::warn!("some stopped processes may still run, {known} of them known");
        }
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
    async fn end(&mut self) -> (Ended, Stopped) {
        self.is_ending = true;
        // On a busy computer the search can take long, and the engine may not wait for
        // it. So first those that are known already. A sandbox ends with us anyway, and
        // there, whoever isn't known yet could go on once the others have ended.
        if !self.crew.is_sandbox() {
            self.kill();
        }
        let mut last = None;
        let is_rest_gone = loop {
            self.crew.look().await;
            // Only a search that finds nobody is the last one.
            if self.crew.found_nobody() {
                break true;
            }
            self.kill();
            // The time only counts from the first kill after a search, or else it
            // could be over before all were killed.
            let last = *last.get_or_insert_with(|| Instant::now() + LAST_WAIT);
            self.pause().await;
            if Instant::now() >= last {
                break false;
            }
        };
        // The program itself ends even if it looks detached, or can't be found.
        // Dropping it does the same, but only after the wait.
        self.kill();
        let _ = timeout(LAST_WAIT, self.exited()).await;
        // Its number is free for others from here on.
        let status = if self.has_exited {
            self.child.wait().await.ok()
        } else {
            None
        };
        self.is_done = true;
        let is_sandbox = self.crew.is_sandbox();
        let ended = status.map_or(UNKNOWN, |status| how(status, is_sandbox));
        let stopped = if is_rest_gone && self.has_exited {
            Stopped::Gone
        } else {
            let processes = self.crew.names_of_left();
            Stopped::Left { processes }
        };
        (ended, stopped)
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
        let wish = self.wish.as_ref().map(|wish| *wish.borrow());
        let has_no_time = self.is_ending || wish == Some(Wish::EndNow);
        if self.crew.is_sandbox() || has_no_time {
            // On a busy computer our process can be gone before the search is done.
            self.kill();
            self.crew.look_at_once();
            self.kill();
        } else {
            self.crew.look_at_once();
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
    use std::sync::Mutex;
    use std::thread;

    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;

    use super::super::crew::Send;
    use super::*;
    use crate::family::Process;
    use crate::family::fake::{
        LINK, Link, Started, finish_searches, hold_searches, process, slow_runtime,
    };

    /// A shell with a `LINK`, of which neither ends when it is hung up.
    struct Stubborn {
        session: Session,
        /// Only these two at first. They end before the link closes, or else that
        /// would let it go on.
        all: Started,
        link: Link,
    }

    impl Stubborn {
        async fn start(send: Send) -> Self {
            // They have this instead of a terminal, or else they would look detached.
            let terminal = "/dev/null";
            let script = format!("trap '' HUP; exec 3<&0; ({LINK}) & echo $!; wait");
            let (mut link, input, output) = Link::new();
            let mut command = Command::new("setsid");
            command.args(["sh", "-c", &script]).stdin(input);
            command.stdout(output).stderr(Stdio::null());
            let child = command.spawn().expect("start");
            // Or else the output would never end.
            drop(command);
            let id = child.id().expect("it runs");
            let all = Started(vec![link.read(), process(&id.to_string())]);
            let id = id_of(id).expect("an id");
            let mut crew = Crew::in_terminal(id, terminal.into(), send);
            crew.look().await;
            assert_eq!(crew.left().len(), 2);
            let session = Session::new(child, crew).expect("a thread");
            Self { session, all, link }
        }

        /// The first child starts another one and ends.
        fn go_on(link: &mut Link, all: &mut Started) {
            let next = link.go_on(&all.0[0]);
            all.0.push(next);
        }
    }

    async fn wait_until_gone(all: &Started) {
        let gone = async {
            while !all.is_gone() {
                sleep(PAUSE).await;
            }
        };
        let gone = timeout(Duration::from_secs(20), gone).await;
        gone.expect("should be gone");
    }

    /// One is new since the last search, and none ends at once when it is killed.
    #[test]
    fn a_program_ends_even_if_the_search_for_it_takes_long() {
        let send = |one: &Process, signal| {
            let one = *one;
            thread::spawn(move || {
                thread::sleep(LAST_WAIT / 4);
                one.send(signal);
            });
        };
        slow_runtime().block_on(async {
            let mut shell = Stubborn::start(send).await;
            let release = hold_searches();
            Stubborn::go_on(&mut shell.link, &mut shell.all);
            thread::spawn(move || {
                thread::sleep(LAST_WAIT + Duration::from_secs(1));
                drop(release);
            });

            // The shell itself may end before it is killed, since its job is over.
            let (_, stopped) = shell.session.end().await;

            assert_eq!(stopped, Stopped::Gone);
            assert!(shell.all.is_gone());
        });
    }

    /// Also what was started after the last search.
    #[test]
    fn a_program_that_is_being_ended_is_killed_if_the_runtime_ends() {
        slow_runtime().block_on(async {
            let mut shell = Stubborn::start(Process::send).await;
            let _release = hold_searches();
            Stubborn::go_on(&mut shell.link, &mut shell.all);
            let ending = shell.session.end();
            assert!(timeout(PAUSE, ending).await.is_err());

            drop(shell.session);

            wait_until_gone(&shell.all).await;
        });
    }

    #[test]
    fn those_that_are_known_are_killed_before_the_search() {
        slow_runtime().block_on(async {
            let mut shell = Stubborn::start(Process::send).await;
            let _release = hold_searches();
            let ending = shell.session.end();
            assert!(timeout(PAUSE, ending).await.is_err());

            // Nothing is dropped yet.
            wait_until_gone(&shell.all).await;
        });
    }

    /// The search between the two kills can be too slow.
    #[tokio::test]
    async fn what_was_found_before_is_killed_first_if_the_runtime_ends() {
        static KILLED: Mutex<Vec<i32>> = Mutex::new(Vec::new());
        let script = "trap '' HUP; for _ in 1 2; do sleep 1000 & echo $!; done; wait";
        let mut command = Command::new("setsid");
        command.args(["sh", "-c", script]);
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        // A shell closes the input of a new job for a moment. Without this, the job
        // would look detached then.
        command.stderr(Stdio::null());
        let mut child = command.spawn().expect("start");
        let output = child.stdout.take().expect("an output");
        let mut lines = BufReader::new(output).lines();
        let mut all = Started(Vec::new());
        for _ in 0..2 {
            let line = lines.next_line().await.expect("read").expect("a line");
            all.0.push(process(&line));
        }
        let [known, new] = [all.0[0], all.0[1]];
        let id = id_of(child.id().expect("it runs")).expect("an id");
        // The shell itself is ended in another way, too.
        let mut crew = Crew::in_terminal(id, "/dev/null".into(), |one, _| {
            KILLED.lock().expect("a list").push(one.id);
        });
        crew.look().await;
        if let Crew::Terminal { known: found, .. } = &mut crew {
            found.retain(|one| *one == known);
        }
        let mut session = Session::new(child, crew).expect("a thread");
        session.is_ending = true;

        drop(session);

        let mut killed = KILLED.lock().expect("a list").clone();
        killed.retain(|one| *one != id.as_raw_nonzero().get());
        assert_eq!(killed[0], known.id);
        killed[1..].sort_unstable();
        let mut both = [known.id, new.id];
        both.sort_unstable();
        assert_eq!(killed[1..], both);
    }

    /// Whoever was started since the last search would go on for a moment. It ends with
    /// us anyway.
    #[test]
    fn in_a_sandbox_nobody_is_killed_before_the_search() {
        slow_runtime().block_on(async {
            let child = Command::new("sleep").arg("1000").spawn().expect("start");
            let id = child.id().expect("it runs");
            let all = Started(vec![process(&id.to_string())]);
            let mut crew = Crew::with_pipes(id_of(id).expect("an id"), "NOT=there".into());
            crew.look().await;
            assert_eq!(crew.left(), all.0);
            let mut session = Session::new(child, crew).expect("a thread");
            let release = hold_searches();

            assert!(timeout(20 * PAUSE, session.end()).await.is_err());
            assert!(!all.is_gone());

            drop(release);
            assert_eq!(session.end().await, (Ended::Signal(9), Stopped::Gone));
        });
    }

    #[test]
    fn a_program_that_has_to_end_now_is_killed_if_the_runtime_ends() {
        slow_runtime().block_on(async {
            for wish in [Wish::Stop, Wish::EndNow] {
                let shell = Stubborn::start(Process::send).await;
                let _release = hold_searches();
                let (wishes, wished) = watch::channel(Wish::Nothing);
                let (says, _state) = watch::channel(State::Runs);
                wish.tell(&wishes);

                // It is dropped in the middle of its first search.
                let watching = shell.session.watch(wished, says);
                assert!(timeout(PAUSE, watching).await.is_err());

                if wish == Wish::EndNow {
                    wait_until_gone(&shell.all).await;
                } else {
                    // It may still want to save something.
                    sleep(20 * PAUSE).await;
                    assert!(!shell.all.is_gone());
                }
            }
        });
    }

    /// It looks detached, so no search finds it.
    #[tokio::test]
    async fn a_program_that_is_not_found_is_only_gone_once_it_has_ended() {
        for (time, stopped) in [
            (LAST_WAIT / 2, Stopped::Gone),
            (2 * LAST_WAIT, Stopped::Left { processes: vec![] }),
        ] {
            let shell = Stubborn::start(Process::send).await;
            let mut session = shell.session;
            let id = id_of(session.child.id().expect("it runs")).expect("an id");
            session.crew = Crew::in_terminal(id, "/missing".into(), Process::send);
            // As if it took this long to end.
            let (sender, exit) = oneshot::channel();
            session.exit = exit;
            let ending = thread::spawn(move || {
                thread::sleep(time);
                let _ = sender.send(());
            });

            assert_eq!(session.end().await, (Ended::Signal(9), stopped));

            ending.join().expect("should not panic");
        }
    }

    /// The last one that was found starts another one, ends, and the time is over.
    #[test]
    fn what_nobody_looked_for_is_never_called_gone() {
        slow_runtime().block_on(async {
            let mut shell = Stubborn::start(|_, _| {}).await;
            let (link, all) = (&mut shell.link, &mut shell.all);
            let meanwhile = async {
                // The first search has begun already.
                let release = hold_searches();
                sleep(2 * LAST_WAIT).await;
                drop(release);
                finish_searches();
                Stubborn::go_on(link, all);
            };

            let ((_, stopped), ()) = tokio::join!(shell.session.end(), meanwhile);

            assert!(!shell.all.is_gone());
            let processes = Vec::new();
            assert_eq!(stopped, Stopped::Left { processes });
        });
    }
}
