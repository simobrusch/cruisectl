//! Runs a program once, in a folder and a process group of its own.

use std::convert::Infallible;
use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::future::pending;
use std::io;
use std::path::Path;
use std::pin::pin;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::sync::CancellationToken;

use super::folder::RunFolder;
use super::group::Group;
use super::user_settings::key_file;
use super::{AiError, Host, Launch, Output, Program, RunFile};

/// In bytes. No story is this long.
const MOST_OUTPUT: usize = 1024 * 1024;
/// Enough for the reason of an error. The rest is read, but not kept.
const MOST_ERRORS: usize = 64 * 1024;
/// How long to read what a program wrote before it ended. Only a process that
/// left its group can still hold the other end open.
const LAST_READ: Duration = Duration::from_secs(5);
/// How long a program may take to end after it has closed its normal output.
const LAST_WAIT: Duration = Duration::from_secs(3);
/// How soon to look again if another run has ended.
const NEXT_TRY: Duration = Duration::from_millis(50);

/// When a run has to end.
#[derive(Clone, Copy)]
pub(super) struct End<'a> {
    pub cancel: &'a CancellationToken,
    pub deadline: Instant,
}

/// Why there is no output.
enum Fault {
    Io(io::Error),
    TooLarge,
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The program, and what it gets of the user's environment.
#[derive(Clone, Copy)]
pub(super) struct Start<'a> {
    pub host: &'a Host,
    pub program: Program,
    pub file: &'a Path,
    pub variables: &'a [(OsString, OsString)],
}

/// Runs a program, ends what it leaves behind, and waits until that is gone. If
/// it takes long, the guard of its group does the rest.
pub(super) async fn start(
    what: Start<'_>,
    launch: &Launch,
    end: End<'_>,
) -> Result<Output, AiError> {
    if end.cancel.is_cancelled() {
        return Err(AiError::Cancelled);
    }
    let folder_error = |error: io::Error| AiError::Folder {
        program: what.program,
        kind: error.kind(),
    };
    let turn = match &launch.lock {
        Some(file) => {
            let turn = until(end, AiError::Busy, turn(file)).await?;
            Some(turn.map_err(folder_error)?)
        }
        None => None,
    };
    let folder = RunFolder::create(&what.host.folder, launch.traces.clone(), turn);
    let folder = folder.map_err(folder_error)?;
    let result = run_in(what, launch, end, &folder).await;
    folder.close();
    result
}

/// Waits until no other run holds this file, here or in another cruisectl.
async fn turn(file: &Path) -> io::Result<File> {
    let file = File::create(file)?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => sleep(NEXT_TRY).await,
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Waits for this, but not longer than allowed. `late` is the error then.
async fn until<T>(
    end: End<'_>,
    late: AiError,
    work: impl Future<Output = T>,
) -> Result<T, AiError> {
    tokio::select! {
        biased;
        () = end.cancel.cancelled() => Err(AiError::Cancelled),
        result = work => Ok(result),
        () = sleep_until(end.deadline) => Err(late),
    }
}

async fn run_in(
    what: Start<'_>,
    launch: &Launch,
    end: End<'_>,
    folder: &RunFolder,
) -> Result<Output, AiError> {
    let program = what.program;
    let cannot_start = |error: io::Error| AiError::Start {
        program,
        kind: error.kind(),
    };
    for (number, key) in (1..).zip(&launch.keys) {
        let file = RunFile::Text(key.clone());
        folder.add(&key_file(number), &file).map_err(cannot_start)?;
    }
    let files = launch.run_files.iter();
    let files = files.map(|(variable, name, file)| Ok((variable, folder.add(name, file)?)));
    let files = files
        .collect::<io::Result<Vec<_>>>()
        .map_err(cannot_start)?;
    let group = Group::start(folder, what.file, |command| {
        command.args(&launch.arguments).env_clear();
        // The later ones win.
        command.envs(what.variables.iter().map(|(name, value)| (name, value)));
        command.envs(launch.variables.iter().map(|(name, value)| (name, value)));
        command.envs(files);
    });
    let mut group = group.map_err(cannot_start)?;
    let result = until(
        end,
        AiError::TooSlow(program),
        talk(&mut group, &launch.input),
    )
    .await;
    if result.is_err() {
        group.ask_to_end(&what.host.limits).await;
    }
    group.end().await;
    result?.map_err(|fault| match fault {
        Fault::Io(error) => cannot_start(error),
        Fault::TooLarge => AiError::TooLarge(program),
    })
}

/// Hands over the input and reads everything until the program has ended.
async fn talk(group: &mut Group, input: &str) -> Result<Output, Fault> {
    let (stdin, stdout, stderr) = group.streams();
    let (mut text, mut errors) = (Vec::new(), Vec::new());
    // The exit code, once it has ended.
    let mut status = None;
    {
        let mut said = pin!(read(stdout, &mut text));
        let mut complaints = pin!(drain(stderr, &mut errors));
        let mut fed = pin!(feed(stdin, input));
        let (mut has_said, mut has_complained) = (false, false);
        let mut last = Instant::now();
        while status.is_none() || !has_said || !has_complained {
            tokio::select! {
                result = &mut said, if !has_said => {
                    result?;
                    has_said = true;
                    last = last.max(Instant::now() + LAST_WAIT);
                }
                result = &mut complaints, if !has_complained => {
                    result?;
                    has_complained = true;
                }
                never = &mut fed => match never {},
                result = group.exited(), if status.is_none() => {
                    status = Some(result?);
                    // Its children may hold the streams open.
                    group.kill().await;
                    last = Instant::now() + LAST_READ;
                }
                // It has said everything, so it is stopped if it doesn't end.
                () = sleep_until(last), if has_said || status.is_some() => break,
            }
        }
    }
    Ok(Output {
        is_success: status.is_none_or(|code| code == Some(0)),
        code: status.flatten(),
        text: String::from_utf8_lossy(&text).into_owned(),
        errors: String::from_utf8_lossy(&errors).into_owned(),
    })
}

/// A program that ends early doesn't read everything, and its exit code or its
/// output says why. So a broken pipe is no error here. This never returns, since
/// only the reading decides when a program is done.
async fn feed(stdin: Option<ChildStdin>, input: &str) -> Infallible {
    if let Some(mut stdin) = stdin {
        let _ = stdin.write_all(input.as_bytes()).await;
    }
    pending().await
}

async fn read(stream: Option<impl AsyncRead + Unpin>, text: &mut Vec<u8>) -> Result<(), Fault> {
    let Some(stream) = stream else { return Ok(()) };
    let most = u64::try_from(MOST_OUTPUT).unwrap_or(u64::MAX);
    stream.take(most + 1).read_to_end(text).await?;
    if text.len() > MOST_OUTPUT {
        return Err(Fault::TooLarge);
    }
    Ok(())
}

async fn drain(stream: Option<impl AsyncRead + Unpin>, text: &mut Vec<u8>) -> Result<(), Fault> {
    let Some(mut stream) = stream else {
        return Ok(());
    };
    let mut part = [0; 4096];
    loop {
        let length = stream.read(&mut part).await?;
        if length == 0 {
            return Ok(());
        }
        let free = MOST_ERRORS - text.len();
        text.extend_from_slice(&part[..length.min(free)]);
    }
}
