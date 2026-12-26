//! Lets clients on the socket use the engine.

mod connection;
mod details;
mod fit;
mod looking;
mod rhythm;

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use self::rhythm::Asked;
use super::Engine;
use super::core::CALL_LIMIT;
use super::lifecycle::BLOCKING_LIMIT;
use super::sessions::running::LAST_KILL;
use super::socket::Socket;

/// How long clients have to take their last messages.
const FAREWELL: Duration = Duration::from_secs(3);
/// How long programs in terminals have to end, before they are killed. With the
/// last kill, it fits into the time for the actions.
const SESSIONS_LIMIT: Duration = Duration::from_secs(10);
const _: () = assert!(SESSIONS_LIMIT.as_secs() + LAST_KILL.as_secs() < CALL_LIMIT.as_secs());
/// How long the last save may take. It runs at the same time, and one more look
/// at a locked database has to fit in as well.
const LAST_SAVE: Duration = Duration::from_millis(2_500);
/// [`Server::close`] never takes longer than this.
const LONGEST_CLOSE: Duration = CALL_LIMIT.saturating_add(FAREWELL);
/// A stop never takes longer than this, so whoever waits for it waits longer.
/// Calls that block a thread may still end after the server has closed.
pub(crate) const LONGEST_STOP: Duration = LONGEST_CLOSE.saturating_add(BLOCKING_LIMIT);

/// The engine and what its clients share. Clones are the same server.
#[derive(Clone)]
pub struct Server {
    engine: Engine,
    /// From now on, no new clients and actions.
    stop: CancellationToken,
    /// All actions have ended, so it is time to say goodbye.
    farewell: CancellationToken,
    /// How many clients are connected.
    clients: Arc<watch::Sender<usize>>,
    asked: Arc<Asked>,
    connections: TaskTracker,
    /// Running actions, also those whose client has left.
    actions: TaskTracker,
}

impl Server {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            stop: CancellationToken::new(),
            farewell: CancellationToken::new(),
            clients: Arc::new(watch::Sender::new(0)),
            asked: Arc::default(),
            connections: TaskTracker::new(),
            actions: TaskTracker::new(),
        }
    }

    /// Serves until a client asks to stop or the socket is lost for good. A
    /// demo also ends some time after the last client left. The clients stay
    /// until [`Server::close`].
    pub async fn run(&self, socket: &mut Socket<'_>, demo: bool) {
        tokio::select! {
            error = self.accept(socket) => tracing::error!("lost the socket: {}", error.kind()),
            () = self.keep_synced() => {}
            () = self.abandoned(), if demo => tracing::info!("nobody uses the demo any more"),
            () = self.stop.cancelled() => tracing::info!("a client asked to stop"),
        }
    }

    /// Ends everything, also the programs in terminals. Meanwhile, running actions
    /// may still finish. Then all clients get their outcomes, the last snapshot and
    /// `Bye`.
    pub async fn close(&self) {
        self.stop.cancel();
        self.engine.give_up_waiting();
        self.actions.close();
        self.connections.close();
        let actions = timeout(CALL_LIMIT, self.actions.wait());
        let sessions = self.engine.end_sessions(SESSIONS_LIMIT);
        let works = timeout(CALL_LIMIT, self.engine.close_works());
        let (actions, (), works) = tokio::join!(actions, sessions, works);
        if actions.is_err() {
            tracing::warn!("{} changes did not finish in time", self.actions.len());
        }
        if works.is_err() {
            // The next start finds out how far they came.
            tracing::warn!("some steps of agents did not end in time");
        }
        // Also ends what runs without a caller, such as questions to Jira.
        self.engine.give_up_running();
        self.farewell.cancel();
        let connections = timeout(FAREWELL, self.connections.wait());
        let (farewell, ()) = tokio::join!(connections, self.engine.save_rest(LAST_SAVE));
        if farewell.is_err() {
            let slow = self.connections.len();
            tracing::warn!("{slow} clients did not take their last messages");
        }
    }

    async fn accept(&self, socket: &mut Socket<'_>) -> io::Error {
        loop {
            match socket.accept().await {
                Ok(stream) => self.welcome(stream),
                Err(error) => return error,
            }
        }
    }

    fn welcome(&self, stream: UnixStream) {
        let server = self.clone();
        self.connections.spawn(async move {
            let (reader, writer) = stream.into_split();
            if let Err(error) = server.serve(reader, writer).await {
                tracing::warn!("closed the connection to a client: {error}");
            }
        });
    }
}

#[cfg(test)]
mod tests;
