//! Asks a program something about a folder in which an agent was. It runs in a
//! sandbox without a terminal, the network or a home, and not for long.

use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use rustix::process::Pid;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::timeout_at;

use super::crew::Crew;
use super::helper::id_of;
use super::places::{Places, Wanted};
use super::program::find;
use super::sandbox::{self, Access, Sandbox};
use super::start::Plan;
use super::starter::on_lasting_thread;
use super::stop::{Session, State, Wish};
use super::{Ended, StartError};

/// Where the system has its programs.
const PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// What to run. It has no `Debug`, since the input can be confidential.
pub struct Question {
    /// One of the system, or in one of the folders.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Exactly these, and `PATH` and the language. Nothing is taken from the
    /// user.
    pub env: Vec<(String, String)>,
    /// Where it starts. A full path without links, as for an agent.
    pub folder: PathBuf,
    /// The agent's own Git folder, shown as `.git` in the folder. Without one, the
    /// folder may have no `.git`.
    pub git: Option<PathBuf>,
    /// What else it can read.
    pub reads: Vec<PathBuf>,
    /// Whether it can write into the folder and the Git folder.
    pub may_write: bool,
    pub input: Vec<u8>,
    /// For each of the two outputs, in bytes.
    pub most_output: usize,
    /// For everything, also for the preparation.
    pub most_time: Duration,
}

/// It has no `Debug` for the same reason.
pub struct Reply {
    pub ended: Ended,
    pub output: Vec<u8>,
    pub errors: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum QuestionError {
    #[error(transparent)]
    Start(#[from] StartError),
    #[error("The program wrote too much and was stopped.")]
    TooLarge,
    #[error("The program took too long and was stopped.")]
    TooSlow,
    #[error("Could not talk to the program: {0}.")]
    Io(io::ErrorKind),
}

impl From<io::Error> for QuestionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// Runs a program and waits until all of it is gone. If this is given up, the
/// program is stopped.
pub async fn ask(question: Question) -> Result<Reply, QuestionError> {
    ask_with(question, sandbox::find()).await
}

pub(super) async fn ask_with(
    mut question: Question,
    bwrap: Option<PathBuf>,
) -> Result<Reply, QuestionError> {
    let input = std::mem::take(&mut question.input);
    let most = question.most_output;
    let deadline = Instant::now() + question.most_time;
    // The helpers have the same deadline, so this is for the rest, such as a slow
    // disk. A program that starts too late is dropped, and that ends it.
    let started = timeout_at(deadline.into(), start(question, bwrap, deadline)).await;
    let started = match started {
        Ok(Ok(started)) => started,
        // What was tried out before the start has the same deadline.
        Ok(Err(error)) if Instant::now() < deadline => return Err(error.into()),
        _ => return Err(QuestionError::TooSlow),
    };
    let (wish, wished) = watch::channel(Wish::Nothing);
    let (says, mut state) = watch::channel(State::Runs);
    tokio::spawn(started.session.watch(wished, says));
    let work = async {
        let ((), output, errors) = tokio::try_join!(
            feed(started.stdin, input),
            read(started.stdout, most),
            read(started.stderr, most)
        )?;
        let (ended, _) = State::done(&mut state).await;
        Ok(Reply {
            ended,
            output,
            errors,
        })
    };
    let result = timeout_at(deadline.into(), work).await;
    // Nobody can wish any more, so what is left is ended at once.
    drop(wish);
    // The log says so if something can not be ended.
    let _ = State::done(&mut state).await;
    result.unwrap_or(Err(QuestionError::TooSlow))
}

/// A program with pipes.
pub(super) struct Started {
    pub session: Session,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
}

/// Prepares everything where nobody waits for this thread.
async fn start(
    question: Question,
    bwrap: Option<PathBuf>,
    deadline: Instant,
) -> Result<Started, StartError> {
    let runtime = Handle::current();
    let starting = spawn_blocking(move || {
        let plan = plan(question, bwrap.as_deref(), deadline)?;
        let started = on_lasting_thread(move || {
            let _runtime = runtime.enter();
            open(plan, Crew::in_sandbox)
        });
        started?.map_err(StartError::from)
    });
    starting.await.map_err(io::Error::other)?
}

fn plan(question: Question, bwrap: Option<&Path>, deadline: Instant) -> Result<Plan, StartError> {
    let bwrap = bwrap.ok_or_else(|| StartError::NoSandbox(sandbox::missing()))?;
    let places = Places::check(Wanted {
        home: None,
        folder: &question.folder,
        git: question.git.as_deref(),
        temp: None,
        covered: &[],
        reads: &question.reads,
        agent_home: None,
    });
    let places = places.map_err(StartError::Unsafe)?;
    let access = if question.may_write {
        Access::Write
    } else {
        Access::Read
    };
    let sandbox = Sandbox::for_question(bwrap, &places, access);
    let mut variables = vec![("PATH".into(), PATH.into()), ("LC_ALL".into(), "C".into())];
    variables.extend(question.env);
    let mut plan = Plan {
        program: find(&question.program, Some(PATH), &places.folder)?,
        arguments: question.args,
        folder: places.folder,
        variables,
        mark: None,
        go_ahead: None,
        open: None,
    };
    plan.enter(sandbox, None, deadline)?;
    Ok(plan)
}

/// Needs a runtime, and a thread that lives as long as the program.
pub(super) fn open(mut plan: Plan, crew: fn(Pid, OsString) -> Crew) -> io::Result<Started> {
    let mut command = Command::new(plan.program);
    command.args(plan.arguments).current_dir(plan.folder);
    command.env_clear().envs(plan.variables).kill_on_drop(true);
    command.stdin(Stdio::piped());
    let way_out = plan.go_ahead.as_mut().and_then(|all| all.way_out.as_mut());
    let mut input = None;
    if let Some(way_out) = way_out {
        command.stdin(way_out.socket()?);
        input = way_out.writer().map(OwnedFd::from);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let id = id_of(child.id().unwrap_or_default())?;
    if let Some(go_ahead) = plan.go_ahead {
        go_ahead.give(id)?;
    }
    let input = input.map(|input| ChildStdin::from_std(input.into()));
    let crew = crew(id, plan.mark.unwrap_or_default());
    Ok(Started {
        stdin: input.transpose()?.or(child.stdin.take()),
        stdout: child.stdout.take(),
        stderr: child.stderr.take(),
        session: Session::new(child, crew)?,
    })
}

/// A program that ends early doesn't read everything, and its exit code says
/// why. So a broken pipe is no error.
async fn feed(pipe: Option<ChildStdin>, input: Vec<u8>) -> Result<(), QuestionError> {
    if let Some(mut pipe) = pipe {
        let _ = pipe.write_all(&input).await;
    }
    Ok(())
}

async fn read(pipe: Option<impl AsyncRead + Unpin>, most: usize) -> Result<Vec<u8>, QuestionError> {
    let mut text = Vec::new();
    let Some(pipe) = pipe else { return Ok(text) };
    let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
    pipe.take(limit).read_to_end(&mut text).await?;
    if text.len() > most {
        return Err(QuestionError::TooLarge);
    }
    Ok(text)
}
