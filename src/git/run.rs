//! Runs a program with limits for its time and its output.

use std::fs::File;
use std::io::Write;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::runtime::Handle;
use tokio::time::{sleep, timeout};

use super::address::without_logins;
use super::error::GitError;

/// How long Git may take to remove its lock files after it was told to stop.
const STOP_TIME: Duration = Duration::from_secs(2);
const STOP_PAUSE: Duration = Duration::from_millis(20);
/// A helper that stays, such as one that keeps a login, can hold the pipe.
const ERRORS_TIME: Duration = Duration::from_millis(300);
const LONGEST_ERROR: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    pub time: Duration,
    pub output: usize,
}

/// Something that must stay until the program has really ended, such as a lock.
pub(super) type Kept = Arc<dyn std::fmt::Debug + Send + Sync>;

/// What a program gets and where its output goes.
#[derive(Debug, Default)]
pub(super) struct Pipes {
    pub input: Option<File>,
    /// Takes the output instead of [`Output::text`].
    pub output: Option<File>,
    pub keep: Vec<Kept>,
}

#[derive(Debug)]
pub(super) struct Output {
    /// `None` if a signal ended it.
    pub code: Option<i32>,
    pub text: Vec<u8>,
    /// The end of what it reported, without control characters and logins.
    pub errors: String,
}

/// Runs the command to its end. It is stopped with all its children when the
/// time is up, when it writes too much, and when the caller stops waiting.
pub(super) async fn run(
    command: &mut Command,
    limits: Limits,
    pipes: Pipes,
) -> Result<Output, GitError> {
    command
        .stdin(pipes.input.map_or_else(Stdio::null, Stdio::from))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let child = command.spawn().map_err(|error| failed(&error))?;
    let mut running = Running(Some(Group {
        child,
        _kept: pipes.keep,
    }));
    let result = timeout(limits.time, running.finish(limits.output, pipes.output)).await;
    let result = result.unwrap_or(Err(GitError::TimedOut));
    if let Some(group) = running.0.take()
        && result.is_err()
    {
        group.stop().await;
    }
    result
}

fn failed(error: &std::io::Error) -> GitError {
    GitError::Failed(error.kind().to_string())
}

/// A program that answers questions. When this is dropped, it is killed with all
/// its children.
pub(super) struct Talk {
    /// Without it, the program ends after its last answer.
    pub questions: Option<ChildStdin>,
    pub answers: BufReader<ChildStdout>,
    _group: Group,
}

pub(super) fn talk(command: &mut Command, kept: Vec<Kept>) -> Result<Talk, GitError> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true);
    let child = command.spawn().map_err(|error| failed(&error))?;
    let mut group = Group { child, _kept: kept };
    let gone = || GitError::Failed("it has no input or output".to_string());
    Ok(Talk {
        questions: Some(group.child.stdin.take().ok_or_else(gone)?),
        answers: BufReader::with_capacity(64 * 1024, group.child.stdout.take().ok_or_else(gone)?),
        _group: group,
    })
}

struct Running(Option<Group>);

impl Running {
    async fn finish(&mut self, longest: usize, target: Option<File>) -> Result<Output, GitError> {
        let gone = || GitError::Failed("it has no output".to_string());
        let child = &mut self.0.as_mut().ok_or_else(gone)?.child;
        let output = child.stdout.take().ok_or_else(gone)?;
        let errors = child.stderr.take().ok_or_else(gone)?;
        let mut end = Vec::new();
        let (status, text) = {
            let mut errors = std::pin::pin!(read_end(errors, &mut end));
            let mut work = std::pin::pin!(async {
                // In this order: once it was waited for, a child of it that
                // still holds the output could not be found any more.
                let text = read_all(output, longest, target).await?;
                let status = child.wait().await.map_err(|error| failed(&error))?;
                Ok::<_, GitError>((status, text))
            });
            tokio::select! {
                done = &mut work => {
                    // What it reported is in the pipe already.
                    let _ = timeout(ERRORS_TIME, errors).await;
                    done?
                }
                () = &mut errors => work.await?,
            }
        };
        Ok(Output {
            code: status.code(),
            text,
            errors: readable(&end),
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let Some(group) = self.0.take() else { return };
        // Without a runtime, `Group` kills it at once.
        if let Ok(runtime) = Handle::try_current() {
            runtime.spawn(group.stop());
        }
    }
}

/// A program and everything it started, unless that left the group.
struct Group {
    child: Child,
    _kept: Vec<Kept>,
}

impl Group {
    /// First asks, because Git then removes its lock files.
    async fn stop(mut self) {
        self.signal(Signal::TERM);
        let start = Instant::now();
        while start.elapsed() < STOP_TIME && !self.has_ended() {
            sleep(STOP_PAUSE).await;
        }
        self.signal(Signal::KILL);
        let _ = self.child.wait().await;
    }

    /// `None` once the program was waited for: another one may have its number.
    fn pid(&self) -> Option<Pid> {
        Pid::from_raw(i32::try_from(self.child.id()?).ok()?)
    }

    fn signal(&self, signal: Signal) {
        if let Some(pid) = self.pid() {
            let _ = kill_process_group(pid, signal);
        }
    }

    /// Keeps the number of the program reserved, so that the rest of the
    /// group can still be stopped.
    fn has_ended(&self) -> bool {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        self.pid()
            .is_none_or(|pid| !matches!(waitid(WaitId::Pid(pid), options), Ok(None)))
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.signal(Signal::KILL);
    }
}

async fn read_all(
    mut source: impl AsyncRead + Unpin,
    longest: usize,
    mut target: Option<File>,
) -> Result<Vec<u8>, GitError> {
    let mut text = Vec::new();
    let mut part = vec![0; 64 * 1024];
    let mut length = 0;
    loop {
        let count = source.read(&mut part).await;
        let count = count.map_err(|error| failed(&error))?;
        length += count;
        if count == 0 {
            return Ok(text);
        }
        if length > longest {
            return Err(GitError::TooMuchOutput);
        }
        match &mut target {
            Some(file) => {
                let written = file.write_all(&part[..count]);
                written.map_err(|error| failed(&error))?;
            }
            None => text.extend_from_slice(&part[..count]),
        }
    }
}

async fn read_end(mut source: impl AsyncRead + Unpin, end: &mut Vec<u8>) {
    let mut part = [0; 1024];
    let mut is_cut = false;
    while let Ok(count @ 1..) = source.read(&mut part).await {
        end.extend_from_slice(&part[..count]);
        let surplus = end.len().saturating_sub(LONGEST_ERROR);
        is_cut |= surplus > 0;
        end.drain(..surplus);
    }
    if is_cut {
        // Half a line could be the second half of a login.
        let line = end.iter().position(|byte| *byte == b'\n');
        end.drain(..line.map_or(end.len(), |at| at + 1));
    }
}

fn readable(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let is_fine = |c: &char| *c == '\n' || !c.is_control();
    let text: String = text.chars().filter(is_fine).collect();
    without_logins(text.trim())
}
