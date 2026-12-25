//! Reads what a program writes, and doesn't wait longer for it than it should.

use std::future::Future;
use std::os::fd::AsFd;
use std::time::Duration;

use rustix::io::{Errno, ioctl_fionread};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use super::stop::State;

/// How long to read what a program wrote before it ended. Something it left
/// behind can hold the output open.
const LAST_READ: Duration = Duration::from_millis(200);
/// In bytes.
const PIECE: usize = 16 * 1024;
/// Read even after that time, in bytes. It is more than a terminal holds, so
/// whoever is slow to read still gets everything.
const LAST_BYTES: usize = 256 * 1024;

pub(super) struct Output<R> {
    /// `None` once everything has been read.
    source: Option<R>,
    state: watch::Receiver<State>,
    /// When to give up, after the program has ended.
    last: Option<Instant>,
    /// What may still be read after that.
    left: usize,
    /// How much waits to be read, in bytes.
    waiting: fn(&R) -> usize,
}

/// Programs can make a pipe much larger than it usually is.
fn in_pipe(pipe: &impl AsFd) -> usize {
    let waiting = ioctl_fionread(pipe).unwrap_or_default();
    usize::try_from(waiting).unwrap_or(usize::MAX)
}

impl<R: AsyncRead + AsFd + Unpin> Output<R> {
    pub fn of_pipe(source: Option<R>, state: watch::Receiver<State>) -> Self {
        Self {
            waiting: in_pipe,
            ..Self::new(source, state)
        }
    }
}

impl<R: AsyncRead + Unpin> Output<R> {
    pub fn new(source: Option<R>, state: watch::Receiver<State>) -> Self {
        Self {
            source,
            state,
            last: None,
            left: LAST_BYTES,
            waiting: |_| 0,
        }
    }

    /// There is nothing more to read then.
    pub fn close(&mut self) {
        self.source = None;
    }

    /// The next piece, and `None` at the end. It may be given up while it waits:
    /// nothing is lost. It ends early with `closed`, but not once the program has
    /// ended.
    pub async fn next(&mut self, closed: impl Future<Output = ()>) -> Option<Vec<u8>> {
        let Self {
            source,
            state,
            last,
            left,
            waiting,
        } = self;
        let mut piece = vec![0; PIECE];
        let reader = source.as_mut()?;
        // Something that writes without end would otherwise keep us from noticing.
        let mut is_over = state.borrow().is_over();
        tokio::pin!(closed);
        let result = loop {
            if is_over && last.is_none() {
                *last = Some(Instant::now() + LAST_READ);
                *left = waiting(reader).max(LAST_BYTES);
            }
            let is_late = last.is_some_and(|last| last <= Instant::now());
            tokio::select! {
                biased;
                () = &mut closed, if last.is_none() => {
                    break Ok(0);
                }
                result = reader.read(&mut piece), if !is_late || *left > 0 => {
                    break result;
                }
                // An error means that nobody watches the program any more.
                _ = state.wait_for(State::is_over), if last.is_none() => {
                    is_over = true;
                }
                () = sleep_until(last.unwrap_or_else(Instant::now)), if last.is_some() => {
                    break Ok(0);
                }
            }
        };
        let length = result.unwrap_or_else(|error| {
            // This is how Linux says that nobody has the terminal open.
            if Errno::from_io_error(&error) != Some(Errno::IO) {
                tracing::warn!("could not read from a program: {}", error.kind());
            }
            0
        });
        if length == 0 {
            *source = None;
            return None;
        }
        if last.is_some() {
            *left = left.saturating_sub(length);
        }
        piece.truncate(length);
        Some(piece)
    }
}
