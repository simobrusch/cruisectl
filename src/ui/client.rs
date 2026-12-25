//! The UI's connection to the engine.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

use crate::engine::LONGEST_STOP;
use crate::engine::lock::{Holder, LockError, holder};
use crate::engine::log::Mark;
use crate::engine::socket::is_mine;
use crate::paths::{Paths, SocketTooLong};
use crate::protocol::{FrameError, PROTOCOL, ToEngine, ToUi, read_frame, write_frame};

/// How long the engine may take to start or to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Longer than any stop takes, with time for a slow computer.
pub const STOP_PATIENCE: Duration = LONGEST_STOP.saturating_add(PATIENCE);
const RETRY_PAUSE: Duration = Duration::from_millis(50);
/// Closes files that the UI got from its own parent, such as a lock of a script
/// around it. Not every shell can name files above 9. All files that Rust opens
/// are closed anyway.
const START_WITHOUT_FILES: &str = r#"exec 3>&- 4>&- 5>&- 6>&- 7>&- 8>&- 9>&-; exec "$0" "$@""#;
/// The longest wait for the first message after the welcome.
const SETTLE: Duration = Duration::from_millis(50);
/// Messages read ahead. A UI that is slower than this skips snapshots.
const READ_AHEAD: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    SocketTooLong(#[from] SocketTooLong),
    #[error("Could not prepare the engine's folders: {0}. Check their permissions.")]
    Folders(io::Error),
    #[error("Could not start the engine: {}. Start cruisectl again.", .0.kind())]
    Start(io::Error),
    #[error("The engine did not start. {0}")]
    DidNotStart(String),
    #[error(
        "Could not connect to the engine: {}. Check the permissions of {}.",
        source.kind(),
        path.display()
    )]
    Connect { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Lock(#[from] LockError),
    #[error("The engine does not answer. Try again in a moment.")]
    NoAnswer,
    #[error("The connection to the engine is gone. Start cruisectl again.")]
    Gone,
    #[error("The engine is still stopping. Try again in a moment.")]
    StillStopping,
}

/// A connection that has been welcomed. Dropping it leaves the engine running.
#[derive(Debug)]
pub struct Client {
    /// The engine at the other end, to tell it from a later one.
    run: Uuid,
    is_new: bool,
    outgoing: mpsc::UnboundedSender<ToEngine>,
    /// Read already to see whether the engine is staying.
    early: VecDeque<ToUi>,
    incoming: mpsc::Receiver<ToUi>,
}

impl Client {
    /// Says hello and waits for the welcome.
    async fn greet(stream: UnixStream, run: Uuid) -> Result<Found, ClientError> {
        let (mut reader, mut writer) = stream.into_split();
        let hello = ToEngine::Hello { protocol: PROTOCOL };
        let said = write_frame(&mut writer, &hello).await;
        let welcome = match said.and(read_frame(&mut reader).await) {
            Ok(Some(welcome @ ToUi::Welcome { .. })) => welcome,
            // It hung up, as an engine does that is about to stop.
            Ok(None) | Err(FrameError::Io(_)) => return Ok(Found::NotReady),
            Ok(Some(_)) | Err(_) => return Err(ClientError::NoAnswer),
        };
        let (outgoing, to_send) = mpsc::unbounded_channel();
        let (received, incoming) = mpsc::channel(READ_AHEAD);
        tokio::spawn(send_all(writer, to_send));
        tokio::spawn(receive_all(reader, welcome, received));
        Ok(Found::Ready(Self {
            run,
            is_new: false,
            outgoing,
            early: VecDeque::new(),
            incoming,
        }))
    }

    /// Whether no engine was running before, so that this one had to be started.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// Queues a message. Fails once the connection is gone.
    pub fn send(&self, message: ToEngine) -> Result<(), ClientError> {
        self.outgoing.send(message).map_err(|_| ClientError::Gone)
    }

    /// The next message, or `None` once the connection is gone. The first one
    /// is always [`ToUi::Welcome`]. Can be dropped without losing a message.
    pub async fn next(&mut self) -> Option<ToUi> {
        match self.early.pop_front() {
            Some(message) => Some(message),
            None => self.incoming.recv().await,
        }
    }

    /// Whether the engine seems to go on. One that stops says `Bye`, but first
    /// removes its socket and may wait for a change to finish.
    async fn is_staying(&mut self, paths: &Paths) -> Result<bool, ClientError> {
        let first = async {
            self.early.extend(self.incoming.recv().await); // The welcome.
            self.incoming.recv().await
        };
        match timeout(SETTLE, first).await {
            Ok(None | Some(ToUi::Bye)) => return Ok(false),
            Ok(Some(message)) => self.early.push_back(message),
            // An engine of another version sends nothing more.
            Err(_) => {}
        }
        // Only a socket that is there counts.
        Ok(holder(&paths.lock)?.is_some_and(|holder| holder.socket.is_some()))
    }

    /// Sends what is queued and leaves. The engine keeps running. Returns whether
    /// it said goodbye itself: then it may not have read everything.
    pub async fn leave(self) -> bool {
        let Self {
            outgoing,
            mut incoming,
            ..
        } = self;
        drop(outgoing);
        // The engine hangs up once it has read everything.
        let mut is_leaving = false;
        while let Some(message) = incoming.recv().await {
            is_leaving |= message == ToUi::Bye;
        }
        is_leaving
    }

    /// Stops the engine and waits until another one can start or has started.
    pub async fn shut_down(mut self, paths: &Paths) -> Result<(), ClientError> {
        // If the engine is gone already, that is fine.
        let _ = self.send(ToEngine::Shutdown);
        let stopped = async {
            while self.next().await.is_some() {}
            while may_be(self.run, holder(&paths.lock)?.as_ref()) {
                sleep(RETRY_PAUSE).await;
            }
            Ok(())
        };
        let stopped = timeout(STOP_PATIENCE, stopped).await;
        stopped.unwrap_or(Err(ClientError::StillStopping))
    }
}

/// What became of one try to connect.
enum Found {
    /// No engine runs.
    Nobody,
    /// An engine is starting, stopping or making its socket again.
    NotReady,
    Ready(Client),
}

async fn send_all(
    mut writer: impl AsyncWrite + Unpin,
    mut messages: mpsc::UnboundedReceiver<ToEngine>,
) {
    while let Some(message) = messages.recv().await {
        // The next call of `send` tells the UI.
        if write_frame(&mut writer, &message).await.is_err() {
            return;
        }
    }
}

/// Ends when the connection breaks, which `next` shows as `None`.
async fn receive_all(
    mut reader: impl AsyncRead + Unpin,
    welcome: ToUi,
    received: mpsc::Sender<ToUi>,
) {
    let mut message = Some(welcome);
    while let Some(next) = message {
        if received.send(next).await.is_err() {
            return;
        }
        message = read_frame(&mut reader).await.unwrap_or(None);
    }
}

/// Whether this engine holds the lock, as far as one can tell.
fn may_be(run: Uuid, holder: Option<&Holder>) -> bool {
    holder.is_some_and(|holder| holder.run.is_none_or(|other| other == run))
}

fn cannot_connect(path: &Path) -> impl FnOnce(io::Error) -> ClientError {
    let path = path.to_path_buf();
    |source| ClientError::Connect { path, source }
}

async fn find(paths: &Paths) -> Result<Found, ClientError> {
    let (run, socket) = match holder(&paths.lock)? {
        None => return Ok(Found::Nobody),
        Some(Holder {
            run: Some(run),
            socket: Some(socket),
        }) => (run, socket),
        Some(_) => return Ok(Found::NotReady),
    };
    let stream = match UnixStream::connect(&socket).await {
        Ok(stream) if is_mine(&stream) => stream,
        Ok(_) => return Ok(Found::NotReady),
        Err(error) if is_nobody(&error) => return Ok(Found::NotReady),
        Err(error) => return Err(cannot_connect(&socket)(error)),
    };
    let greeted = timeout(PATIENCE, Client::greet(stream, run)).await;
    let found = greeted.unwrap_or(Err(ClientError::NoAnswer))?;
    // Another engine may have taken over the path before this connected.
    let is_same = holder(&paths.lock)?.is_some_and(|holder| holder.run == Some(run));
    Ok(if is_same { found } else { Found::NotReady })
}

/// Like `find`, but an engine that is just stopping is not ready.
async fn find_staying(paths: &Paths) -> Result<Found, ClientError> {
    let mut found = find(paths).await?;
    if let Found::Ready(client) = &mut found
        && !client.is_staying(paths).await?
    {
        return Ok(Found::NotReady);
    }
    Ok(found)
}

/// The socket is gone, nobody listens on it any more, or the engine stopped
/// before it let this client in.
fn is_nobody(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset
    )
}

/// Connects to the engine, or returns `None` if none is running. If one is
/// stopping, this waits for its end.
pub async fn connect(paths: &Paths) -> Result<Option<Client>, ClientError> {
    connect_within(paths, STOP_PATIENCE).await
}

async fn connect_within(paths: &Paths, limit: Duration) -> Result<Option<Client>, ClientError> {
    let end = Instant::now() + limit;
    loop {
        match find(paths).await? {
            Found::Ready(client) => return Ok(Some(client)),
            Found::Nobody => return Ok(None),
            Found::NotReady if Instant::now() >= end => return Err(ClientError::NoAnswer),
            Found::NotReady => sleep(RETRY_PAUSE).await,
        }
    }
}

/// Connects to the engine, and starts `program`, a full path, as the engine if
/// none runs. If one is stopping, this waits for its end first.
pub async fn connect_or_start(
    program: &Path,
    paths: &Paths,
    demo: bool,
) -> Result<Client, ClientError> {
    let limits = Limits {
        stop: STOP_PATIENCE,
        start: PATIENCE,
    };
    start_within(program, paths, demo, limits).await
}

/// How long to wait for an engine that cannot be reached, and for a new one.
#[derive(Clone, Copy)]
struct Limits {
    stop: Duration,
    start: Duration,
}

async fn start_within(
    program: &Path,
    paths: &Paths,
    demo: bool,
    limits: Limits,
) -> Result<Client, ClientError> {
    let log = Mark::now(&paths.log_dir);
    let mut end = Instant::now() + limits.stop;
    let mut engine: Option<Child> = None;
    loop {
        let found = find_staying(paths).await?;
        let ended = match &mut engine {
            Some(engine) => engine.try_wait().map_err(ClientError::Start)?,
            None => None,
        };
        let is_late = Instant::now() >= end;
        match found {
            Found::Ready(client) => {
                let is_new = engine.is_some();
                return Ok(Client { is_new, ..client });
            }
            Found::NotReady if is_late && engine.is_none() => return Err(ClientError::NoAnswer),
            Found::NotReady if !is_late => {}
            Found::Nobody if !is_late && ended.is_none_or(|status| status.success()) => {
                // An engine that ended well had found another one, which has
                // ended as well by now.
                if engine.is_none() {
                    end = Instant::now() + limits.start;
                }
                if engine.is_none() || ended.is_some() {
                    engine = Some(start(program, paths, demo)?);
                }
            }
            _ => return Err(did_not_start(&log, paths, ended)),
        }
        sleep(RETRY_PAUSE).await;
    }
}

/// Tokio waits for the process in the background once the handle is dropped.
fn start(program: &Path, paths: &Paths, demo: bool) -> Result<Child, ClientError> {
    paths.check_socket()?;
    paths.create_dirs().map_err(ClientError::Folders)?;
    // The shell would only report a number.
    program.metadata().map_err(ClientError::Start)?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", START_WITHOUT_FILES])
        .arg(program)
        .arg("engine");
    if demo {
        command.arg("--demo");
    } else {
        command.args(["--profile", paths.profile.name()]);
    }
    // The folder that the UI was started in may be on a disk to be removed.
    command
        .current_dir(&paths.data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(ClientError::Start)
}

fn did_not_start(log: &Mark, paths: &Paths, ended: Option<ExitStatus>) -> ClientError {
    let folder = paths.log_dir.display();
    let lines = log.new_lines(&paths.log_dir).unwrap_or_default();
    ClientError::DidNotStart(match ended {
        _ if !lines.is_empty() => format!("The end of its log in {folder}:\n{lines}"),
        Some(status) => format!("It ended with {status} and logged nothing. Try again."),
        None => format!("It logged nothing in {folder}. Try again."),
    })
}

#[cfg(test)]
#[path = "client_tests.rs"]
pub(super) mod tests;
