//! Agents that nobody watches: with pipes instead of a terminal.

use std::future::pending;
use std::io;
use std::path::Path;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, watch};
use tokio::task::AbortHandle;

use super::crew::Crew;
use super::environment::proxies;
use super::memory;
use super::network::{Internet, Open, Outside, Refusals};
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
    refusals: Refusals,
    has_memory_limit: bool,
}

/// Starts an agent, writes `input` to its standard input, and closes that then.
/// Only an agent, since there is no reason to run anything else unwatched. The
/// rest is as for [`start`](super::start).
pub fn start_piped(launch: Launch, input: Vec<u8>) -> Result<Piped, StartError> {
    let bwrap = sandbox::find();
    start_piped_with(launch, input, bwrap.as_deref(), Arc::new(Internet))
}

/// `bwrap` is its path, if there is one.
pub(crate) fn start_piped_with(
    launch: Launch,
    input: Vec<u8>,
    bwrap: Option<&Path>,
    outside: Arc<dyn Outside>,
) -> Result<Piped, StartError> {
    let runtime = Handle::try_current().map_err(io::Error::other)?;
    let Limits::Agent { home, .. } = &launch.limits else {
        let why = "only an agent in a sandbox can run without a terminal.";
        return Err(StartError::Unsafe(why.into()));
    };
    let home = home.clone();
    let left_out = proxies(&launch.env);
    let bus = memory::bus(&launch.env);
    let mut plan = plan(launch, bwrap, &left_out, false, outside)?;
    let group = memory::group(&bus);
    let has_memory_limit = group.is_some();
    if let Some(group) = group {
        plan.enter_group(group);
    }
    let open = plan.open.take();
    let refusals = open.as_ref().map(Open::refusals).unwrap_or_default();
    let started = on_lasting_thread({
        let runtime = runtime.clone();
        move || {
            let _runtime = runtime.enter();
            quiet::open(plan, Crew::with_pipes)
        }
    });
    let mut started = started?.map_err(StartError::from)?;
    started.session = started.session.keep(home, open);
    let _runtime = runtime.enter();
    let mut piped = Piped::new(started, input, left_out);
    piped.has_memory_limit = has_memory_limit;
    piped.refusals = refusals;
    Ok(piped)
}

impl Piped {
    /// Needs a runtime.
    fn new(started: Started, input: Vec<u8>, left_out: Vec<String>) -> Self {
        let (wish, wished) = watch::channel(Wish::Nothing);
        let (says, state) = watch::channel(State::Runs);
        tokio::spawn(started.session.watch(wished, says));
        let feeder = tokio::spawn(feed(started.stdin, input));
        let (tell, errors) = watch::channel(None);
        let mut pipe = Output::of_pipe(started.stderr, state.clone());
        tokio::spawn(async move {
            let mut tail = Tail::new(MOST_ERRORS);
            while let Some(piece) = pipe.next(pending()).await {
                tail.add(&piece);
            }
            tell.send_replace(Some(tail.text()));
        });
        Self {
            output: Mutex::new(Output::of_pipe(started.stdout, state.clone())),
            errors,
            feeder: feeder.abort_handle(),
            state,
            wish,
            left_out,
            refusals: Refusals::default(),
            has_memory_limit: false,
        }
    }

    /// The names of the user's own proxies, which the agent doesn't use. It may not
    /// reach its service without them. So show this.
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// What it wanted to reach and wasn't allowed to, or couldn't: short sentences
    /// without a full stop, each with its host. They are safe to show, but the
    /// program can ask for any name. Only the first ones are kept.
    pub fn blocked(&self) -> Vec<String> {
        self.refusals.all()
    }

    /// Whether something limits the memory of the agent with all its children.
    /// Without systemd nothing does. So show this.
    pub fn has_memory_limit(&self) -> bool {
        self.has_memory_limit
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

    /// Says at the end that something of it still runs, though nothing does. No
    /// test can start something that nobody can end.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn pretend_left(mut self) -> Self {
        let mut real = self.state.clone();
        let (says, state) = watch::channel(State::Runs);
        tokio::spawn(async move {
            let (ended, _) = State::done(&mut real).await;
            let processes = Vec::new();
            says.send_replace(State::Done(ended, Stopped::Left { processes }));
        });
        self.state = state;
        self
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
