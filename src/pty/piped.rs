//! Agents that nobody watches: with pipes instead of a terminal.

use std::future::pending;
use std::io;
use std::path::Path;

use tokio::io::AsyncWriteExt;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, watch};
use tokio::task::AbortHandle;

use super::crew::Crew;
use super::environment::with_login;
use super::output::Output;
use super::quiet::{self, Started};
use super::sandbox;
use super::start::plan;
use super::starter::on_lasting_thread;
use super::stop::{State, Wish};
use super::{Ended, Launch, Limits, StartError, Stopped, Tail};

/// How much of the end of the errors is kept, in bytes.
const MOST_ERRORS: usize = 16 * 1024;

/// An agent without a terminal. All of this can be used at the same time. If it
/// is dropped, the program and its children are ended at once.
///
/// Somebody has to read, or the program waits when its pipe is full.
pub struct Piped {
    output: Mutex<Output<ChildStdout>>,
    /// The end of them, once there will be no more.
    errors: watch::Receiver<Option<String>>,
    feeder: AbortHandle,
    state: watch::Receiver<State>,
    wish: watch::Sender<Wish>,
    left_out: Vec<String>,
}

/// Starts an agent, writes `input` to its standard input, and closes that then.
/// Only an agent, since there is no reason to run anything else unwatched. The
/// rest is as for [`start`](super::start).
pub fn start_piped(launch: Launch, input: Vec<u8>) -> Result<Piped, StartError> {
    start_piped_with(launch, input, sandbox::find().as_deref())
}

/// `bwrap` is its path, if there is one.
pub(crate) fn start_piped_with(
    launch: Launch,
    input: Vec<u8>,
    bwrap: Option<&Path>,
) -> Result<Piped, StartError> {
    let runtime = Handle::try_current().map_err(io::Error::other)?;
    let Limits::Agent { home, .. } = &launch.limits else {
        let why = "only an agent in a sandbox can run without a terminal.";
        return Err(StartError::Unsafe(why.into()));
    };
    let home = home.clone();
    let left_out = with_login(&launch.env);
    let plan = plan(launch, bwrap, &left_out, false)?;
    let started = on_lasting_thread({
        let runtime = runtime.clone();
        move || {
            let _runtime = runtime.enter();
            quiet::open(plan, Crew::with_pipes)
        }
    });
    let mut started = started?.map_err(StartError::from)?;
    started.session = started.session.keep(home);
    let _runtime = runtime.enter();
    Ok(Piped::new(started, input, left_out))
}

impl Piped {
    /// Needs a runtime.
    fn new(started: Started, input: Vec<u8>, left_out: Vec<String>) -> Self {
        let (wish, wished) = watch::channel(Wish::Nothing);
        let (says, state) = watch::channel(State::Runs);
        tokio::spawn(started.session.watch(wished, says));
        let feeder = tokio::spawn(feed(started.stdin, input));
        let (tell, errors) = watch::channel(None);
        let mut pipe = Output::new(started.stderr, state.clone());
        tokio::spawn(async move {
            let mut tail = Tail::new(MOST_ERRORS);
            while let Some(piece) = pipe.next(pending()).await {
                tail.add(&piece);
            }
            tell.send_replace(Some(tail.text()));
        });
        Self {
            output: Mutex::new(Output::new(started.stdout, state.clone())),
            errors,
            feeder: feeder.abort_handle(),
            state,
            wish,
            left_out,
        }
    }

    /// The variables that the agent didn't get, because they hold a login. Without
    /// the address of its proxy, it may not reach its service. So show this.
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// The next piece of what the program writes, and `None` at the end. It may
    /// be given up while it waits: nothing is lost.
    pub async fn read(&self) -> Option<Vec<u8>> {
        self.output.lock().await.next(pending()).await
    }

    /// The end of what it wrote to its standard error. Waits until there is no
    /// more, which is after the end of the program at the latest.
    pub async fn errors(&self) -> String {
        let mut errors = self.errors.clone();
        let errors = errors.wait_for(Option::is_some).await;
        errors.map_or_else(|_| String::new(), |text| text.clone().unwrap_or_default())
    }

    /// Waits until the program and all that belongs to it have ended. If the
    /// program itself can't be ended, this says `Signal(9)`.
    pub async fn wait(&self) -> Ended {
        State::done(&mut self.state.clone()).await.0
    }

    /// Asks everything in the sandbox to end, as Ctrl+C does, gives it ten
    /// seconds, and then ends what is left. It says whether that worked, also
    /// when the program has ended before.
    pub async fn stop(&self) -> Stopped {
        // Before the first pause, so that it counts even if this is given up.
        Wish::Stop.tell(&self.wish);
        State::done(&mut self.state.clone()).await.1
    }

    /// Ends everything without asking.
    pub fn end_now(&self) {
        Wish::EndNow.tell(&self.wish);
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        self.feeder.abort();
    }
}

/// A program that ends early doesn't read everything, and its exit code says
/// why. So a broken pipe is no error.
async fn feed(pipe: Option<ChildStdin>, input: Vec<u8>) {
    if let Some(mut pipe) = pipe {
        let _ = pipe.write_all(&input).await;
    }
}
