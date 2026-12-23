//! Talks to a program in its terminal.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use pty_process::{OwnedReadPty, OwnedWritePty, Pty};
use rustix::io::Errno;
use rustix::termios::{Winsize, tcsetwinsize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep_until, timeout_at};

use super::stop::{Session, State, Wish};
use super::{Ended, Size, Stopped};

/// How long to read what a program wrote before it ended. Something it left
/// behind can hold the terminal open.
const LAST_READ: Duration = Duration::from_millis(200);
/// How long before the end of the time for all to kill those that are left.
const LAST_STEP: Duration = Duration::from_secs(1);
/// In bytes.
const PIECE: usize = 16 * 1024;
/// Read even after that time, in bytes. It is more than a terminal holds, so
/// whoever is slow to read still gets everything.
const LAST_BYTES: usize = 256 * 1024;
/// What may wait for a program that doesn't read, in bytes.
const MOST_WAITING: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("The program isn't reading, and too much is waiting for it already.")]
    Full,
    #[error("The program has ended.")]
    Ended,
}

/// A program that was started. All of this can be used at the same time. If it
/// is dropped, the program and its children are ended at once.
pub struct Running {
    output: Mutex<Output>,
    input: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
    /// A second handle, since writing may hold the first one for long. `None`
    /// once the terminal was closed.
    terminal: std::sync::Mutex<Option<OwnedFd>>,
    writer: AbortHandle,
    state: watch::Receiver<State>,
    wish: watch::Sender<Wish>,
    is_shell: bool,
    left_out: Vec<String>,
}

struct Output {
    /// `None` once everything has been read.
    pty: Option<OwnedReadPty>,
    /// When to give up, after the program has ended.
    last: Option<Instant>,
    /// What may still be read after that.
    left: usize,
}

impl Running {
    /// Needs a runtime.
    pub(super) fn new(
        pty: Pty,
        session: Session,
        is_shell: bool,
        left_out: Vec<String>,
    ) -> io::Result<Self> {
        let terminal = pty.as_fd().try_clone_to_owned()?;
        let (read, write) = pty.into_split();
        let (input, pieces) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let writer = tokio::spawn(feed(write, pieces, Arc::clone(&waiting)));
        let (wish, wished) = watch::channel(Wish::Nothing);
        let (says, state) = watch::channel(State::Runs);
        tokio::spawn(session.watch(wished, says));
        let output = Output {
            pty: Some(read),
            last: None,
            left: LAST_BYTES,
        };
        Ok(Self {
            output: Mutex::new(output),
            input,
            waiting,
            terminal: Some(terminal).into(),
            writer: writer.abort_handle(),
            state,
            wish,
            is_shell,
            left_out,
        })
    }

    /// The variables that an agent didn't get, because they hold a login. Without
    /// the address of its proxy, it may not reach its service. So show this.
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// The next piece of what the program writes, and `None` at the end. It may
    /// be given up while it waits: nothing is lost. A shell that is stopped has
    /// no terminal any more, so its last words are not there.
    pub async fn read(&self) -> Option<Vec<u8>> {
        let mut output = self.output.lock().await;
        let mut state = self.state.clone();
        let mut wish = self.wish.subscribe();
        let mut piece = vec![0; PIECE];
        let Output { pty, last, left } = &mut *output;
        let source = pty.as_mut()?;
        // Something that writes without end would otherwise keep us from noticing.
        if last.is_none() && state.borrow().is_over() {
            *last = Some(Instant::now() + LAST_READ);
        }
        let result = loop {
            let is_late = last.is_some_and(|last| last <= Instant::now());
            tokio::select! {
                biased;
                _ = wish.wait_for(|wish| *wish > Wish::Nothing), if self.is_shell && last.is_none() => {
                    break Ok(0);
                }
                result = source.read(&mut piece), if !is_late || *left > 0 => {
                    break result;
                }
                // An error means that nobody watches the program any more.
                _ = state.wait_for(State::is_over), if last.is_none() => {
                    *last = Some(Instant::now() + LAST_READ);
                }
                () = sleep_until(last.unwrap_or_else(Instant::now)), if last.is_some() => {
                    break Ok(0);
                }
            }
        };
        let length = result.unwrap_or_else(|error| {
            // This is how Linux says that nobody has the terminal open.
            if Errno::from_io_error(&error) != Some(Errno::IO) {
                tracing::warn!("could not read from a terminal: {}", error.kind());
            }
            0
        });
        if length == 0 {
            *pty = None;
            return None;
        }
        if last.is_some() {
            *left = left.saturating_sub(length);
        }
        piece.truncate(length);
        Some(piece)
    }

    /// Hands this over without waiting until the program reads it.
    pub fn write(&self, bytes: &[u8]) -> Result<(), WriteError> {
        if self.state.borrow().is_over() {
            return Err(WriteError::Ended);
        }
        let length = bytes.len();
        let before = self.waiting.fetch_add(length, Ordering::Relaxed);
        if before.saturating_add(length) > MOST_WAITING {
            self.waiting.fetch_sub(length, Ordering::Relaxed);
            return Err(WriteError::Full);
        }
        let sent = self.input.send(bytes.to_vec());
        sent.map_err(|_| WriteError::Ended)
    }

    /// Tells the program that its terminal has another size.
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let terminal = self.terminal.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(terminal) = &*terminal {
            tcsetwinsize(terminal, window(size))?;
        }
        Ok(())
    }

    /// Waits until the program and all that belongs to it have ended. If the
    /// program itself can't be ended, this says `Signal(9)`.
    pub async fn wait(&self) -> Ended {
        State::done(&mut self.state.clone()).await.0
    }

    /// Closes the terminal for the program, gives it a moment, and then ends it
    /// and all that belongs to it. It says whether that worked, also when the
    /// program has ended before.
    pub async fn stop(&self) -> Stopped {
        self.ask_to_end().await;
        State::done(&mut self.state.clone()).await.1
    }

    async fn ask_to_end(&self) {
        // Before the first pause, so that it counts even if this is given up.
        self.wish(Wish::Stop);
        if self.is_shell && !self.state.borrow().is_over() {
            self.close().await;
        }
    }

    fn wish(&self, wish: Wish) {
        self.wish.send_if_modified(|now| {
            let is_more = wish > *now;
            *now = wish.max(*now);
            is_more
        });
    }

    /// Gives away our side of the terminal, and the system hangs up. That also
    /// reaches programs that may not get a signal from us, such as `sudo`.
    async fn close(&self) {
        self.writer.abort();
        *self.terminal.lock().unwrap_or_else(PoisonError::into_inner) = None;
        // Whoever reads has heard of the wish and gives this up.
        self.output.lock().await.pty = None;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.writer.abort();
    }
}

/// Stops all of these at the same time, and says for each what came of it. Those
/// that take too long are killed in time before the limit.
///
/// The engine has to call this before its runtime ends. Without it, agents are
/// killed at once, and shells only hear that their terminal is closed: what
/// ignores that goes on, and nobody says what is left.
pub async fn stop_all<'a>(
    all: impl IntoIterator<Item = &'a Running>,
    limit: Duration,
) -> Vec<Stopped> {
    let all: Vec<_> = all.into_iter().collect();
    let end = Instant::now() + limit;
    let patience = async {
        for one in &all {
            one.ask_to_end().await;
        }
        for one in &all {
            one.wait().await;
        }
    };
    let _ = timeout_at(end - LAST_STEP.min(limit / 2), patience).await;
    for one in &all {
        one.wish(Wish::EndNow);
    }
    let mut results = Vec::new();
    for one in all {
        let result = timeout_at(end, State::done(&mut one.state.clone())).await;
        let processes = Vec::new();
        results.push(result.map_or(Stopped::Left { processes }, |(_, stopped)| stopped));
    }
    results
}

/// Programs calculate with this, and some would divide by 0.
pub(super) fn window(size: Size) -> Winsize {
    Winsize {
        ws_row: size.rows.max(1),
        ws_col: size.columns.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

async fn feed(
    mut pty: OwnedWritePty,
    mut pieces: mpsc::UnboundedReceiver<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
) {
    while let Some(piece) = pieces.recv().await {
        // Whoever reads finds out that the program has ended.
        if pty.write_all(&piece).await.is_err() {
            break;
        }
        waiting.fetch_sub(piece.len(), Ordering::Relaxed);
    }
}
