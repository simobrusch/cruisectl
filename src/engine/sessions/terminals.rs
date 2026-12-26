//! All running sessions, and the way to them.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::begin::{CRASHED, ENDING, Place, Start, begin};
use super::pace::Busy;
use super::status::Patience;
use super::viewers::{Client, Viewers};
#[cfg(test)]
use super::worker::Steps;
use super::worker::{Command, is_typed};
use super::{TOO_LONG, Told};
use crate::domain::{How, SessionState};
use crate::engine::own_thread::OwnThread;
use crate::protocol::{Input, MAX_INPUT};
use crate::pty::{self, Leftover, Running, Stopped};
use crate::terminal::{Size, View};

/// For the history of all sessions together, in bytes.
pub const HISTORY: usize = 64 * 1024 * 1024;
/// Of so many ended sessions, the last view stays.
const MAX_ENDED: usize = 32;

const UNKNOWN: &str = "This session is not there any more.";
const NOT_OPEN: &str = "This session isn't open here.";
const HAS_ENDED: &str = "This session has ended.";

/// Clones share the same sessions. When the last one goes, all programs end.
#[derive(Clone, Default)]
pub struct Terminals(Arc<Shared>);

pub struct Shared {
    pub patience: Patience,
    /// For all sessions together, in bytes.
    history: usize,
    /// Only started with the first session.
    thread: Mutex<Option<OwnThread>>,
    /// Never locked for longer than a look.
    pub sessions: Mutex<Sessions>,
    /// For the history of each session, in bytes.
    pub budget: watch::Sender<usize>,
    /// How many sessions are starting right now or running.
    pub count: watch::Sender<Count>,
    pub busy: Busy,
    given_up: CancellationToken,
    #[cfg(test)]
    pub steps: Steps,
}

#[derive(Clone, Copy, Default)]
pub struct Count {
    pub starting: usize,
    pub running: usize,
}

#[derive(Default)]
pub struct Sessions {
    pub running: HashMap<Uuid, Entry>,
    /// The last views, oldest first.
    ended: VecDeque<(Uuid, Option<Arc<View>>)>,
    /// Nothing starts any more.
    pub is_closed: bool,
}

pub struct Entry {
    pub running: Arc<Running>,
    pub commands: mpsc::Sender<Command>,
    pub viewers: watch::Sender<Viewers>,
    /// Set if someone stops it: the state that it has then.
    pub stopped: Arc<OnceLock<SessionState>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            patience: Patience::default(),
            history: HISTORY,
            thread: Mutex::default(),
            sessions: Mutex::default(),
            budget: watch::Sender::new(HISTORY),
            count: watch::Sender::new(Count::default()),
            busy: Busy::default(),
            given_up: CancellationToken::new(),
            #[cfg(test)]
            steps: Steps::default(),
        }
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Terminals {
    #[cfg(test)]
    pub fn with(patience: Patience, history: usize) -> Self {
        Self(Arc::new(Shared {
            patience,
            history,
            ..Shared::default()
        }))
    }

    fn handle(&self) -> Result<Handle, String> {
        let mut thread = lock(&self.0.thread);
        if let Some(thread) = &*thread {
            return Ok(thread.handle().clone());
        }
        let started = OwnThread::start("terminals");
        let started = started.map_err(|error| {
            format!(
                "Could not start the terminals: {}. Try again.",
                error.kind()
            )
        })?;
        Ok(thread.insert(started).handle().clone())
    }

    /// Starts a program and tells from then on what becomes of it. It starts even
    /// if the caller stops waiting.
    pub async fn start(&self, start: Start) -> Result<watch::Receiver<Told>, String> {
        let place = Place::take(&self.0)?;
        let handle = self.handle()?;
        let starting = handle.spawn(begin(place, start));
        // The end of the engine also cuts it off.
        starting.await.unwrap_or_else(|_| {
            let is_ending = self.sessions().is_closed;
            Err(if is_ending { ENDING } else { CRASHED }.into())
        })
    }

    pub fn sessions(&self) -> MutexGuard<'_, Sessions> {
        lock(&self.0.sessions)
    }

    /// From now on, the client gets the views of this session. Of one that has
    /// ended, it gets the last view and the end.
    pub fn open(&self, session: Uuid, client: Client, size: Size) -> Result<(), &'static str> {
        let sessions = self.sessions();
        if let Some(entry) = sessions.running.get(&session) {
            client.desk.open(session);
            entry.viewers.send_modify(|x| x.open(client, size));
            return Ok(());
        }
        let mut ended = sessions.ended.iter();
        let (_, view) = ended.find(|(id, _)| *id == session).ok_or(UNKNOWN)?;
        client.desk.open(session);
        client.desk.put(session, |mail| {
            mail.view.clone_from(view);
            mail.has_ended = true;
        });
        Ok(())
    }

    pub fn close(&self, session: Uuid, client: &Client) -> Result<(), &'static str> {
        if !client.desk.close(session) {
            return Err(NOT_OPEN);
        }
        if let Some(entry) = self.sessions().running.get(&session) {
            entry
                .viewers
                .send_modify(|viewers| viewers.close(client.id));
        }
        Ok(())
    }

    /// The client has left.
    pub fn close_all(&self, client: &Client) {
        for session in client.desk.opened() {
            // It is open, so this can't fail.
            let _ = self.close(session, client);
        }
    }

    fn with_open<T>(
        &self,
        session: Uuid,
        client: &Client,
        act: impl FnOnce(&Entry) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let sessions = self.sessions();
        let is_open = client.desk.is_open(session);
        match sessions.running.get(&session) {
            Some(entry) if is_open => act(entry),
            Some(_) => Err(NOT_OPEN),
            None if sessions.ended.iter().any(|(id, _)| *id == session) => Err(HAS_ENDED),
            None => Err(UNKNOWN),
        }
    }

    /// Waits while the session has much to do, so that no key gets lost.
    pub async fn input(
        &self,
        session: Uuid,
        client: &Client,
        input: Input,
    ) -> Result<(), &'static str> {
        let commands = self.with_open(session, client, |entry| {
            if matches!(&input, Input::Paste { text, .. } if text.len() > MAX_INPUT) {
                return Err(TOO_LONG);
            }
            // First, so that the program has the size of this client by then.
            if is_typed(&input) {
                entry.viewers.send_if_modified(|x| x.typed(client.id));
            }
            if let Input::Focus(has_focus) = input {
                entry.viewers.send_if_modified(|viewers| {
                    viewers.focus(client.id, has_focus);
                    // Nothing to do for it now.
                    false
                });
            }
            Ok(entry.commands.clone())
        })?;
        let client = client.id;
        send(&commands, Command::Input { client, input }).await
    }

    pub fn resize(&self, session: Uuid, client: &Client, size: Size) -> Result<(), &'static str> {
        self.with_open(session, client, |entry| {
            entry.viewers.send_modify(|x| x.resize(client.id, size));
            Ok(())
        })
    }

    pub async fn history(
        &self,
        session: Uuid,
        client: &Client,
        before: u64,
        count: usize,
    ) -> Result<(), &'static str> {
        let commands = self.with_open(session, client, |entry| Ok(entry.commands.clone()))?;
        let command = Command::History {
            client: client.id,
            before,
            count,
        };
        send(&commands, command).await
    }

    /// Forgets what the program wants to get from the user.
    pub async fn reset(&self, session: Uuid, client: &Client) -> Result<(), &'static str> {
        let commands = self.with_open(session, client, |entry| Ok(entry.commands.clone()))?;
        send(&commands, Command::Reset).await
    }

    /// For all sessions that the client has open.
    pub fn set_colors(&self, client: &Client) {
        for entry in self.sessions().running.values() {
            let change = |x: &mut Viewers| x.set_colors(client.id, &client.colors);
            entry.viewers.send_modify(change);
        }
    }

    /// Ends the program and all that belongs to it. Its state tells when.
    pub fn stop(&self, session: Uuid) -> Result<(), &'static str> {
        self.stop_as(session, SessionState::Ended(How::Stopped))
    }

    /// The same for an agent that may not go on. The user sees why.
    pub fn stop_because(&self, session: Uuid, why: String) -> Result<(), &'static str> {
        self.stop_as(session, SessionState::Failed(why))
    }

    fn stop_as(&self, session: Uuid, state: SessionState) -> Result<(), &'static str> {
        let sessions = self.sessions();
        let entry = match sessions.running.get(&session) {
            Some(entry) => entry,
            None if sessions.ended.iter().any(|(id, _)| *id == session) => return Err(HAS_ENDED),
            None => return Err(UNKNOWN),
        };
        // An error means that it is being stopped already.
        let _ = entry.stopped.set(state);
        let running = Arc::clone(&entry.running);
        let handle = self.handle().map_err(|_| UNKNOWN)?;
        handle.spawn(async move {
            // The session tells what is left.
            let _ = running.stop().await;
        });
        Ok(())
    }

    #[cfg(test)]
    pub fn crash(&self, session: Uuid) {
        let sessions = self.sessions();
        let sent = sessions.running[&session].commands.try_send(Command::Crash);
        assert!(sent.is_ok(), "should be sent");
    }

    /// From now on, holds up the thread of all sessions until something comes or
    /// nobody can send it any more.
    #[cfg(test)]
    pub async fn block(&self, release: std::sync::mpsc::Receiver<()>) {
        let handle = self.handle().expect("a thread");
        let (began, begun) = tokio::sync::oneshot::channel();
        handle.spawn(async move {
            let _ = began.send(());
            release.recv()
        });
        begun.await.expect("should begin");
    }

    /// Does one search after the other, and those from now on only after the sender
    /// is gone. For this, no session may have started yet.
    #[cfg(test)]
    pub fn hold_searches(&self) -> impl Fn() -> std::sync::mpsc::Sender<()> + use<> {
        use crate::family::fake::{hold_searches, slow_runtime};
        let thread = OwnThread::with("terminals", slow_runtime()).expect("a thread");
        let handle = thread.handle().clone();
        assert!(lock(&self.0.thread).replace(thread).is_none());
        move || {
            let _runtime = handle.enter();
            hold_searches()
        }
    }

    #[cfg(test)]
    pub fn is_starting(&self) -> bool {
        self.0.count.borrow().starting > 0
    }

    #[cfg(test)]
    pub fn steps(&self) -> &Steps {
        &self.0.steps
    }

    /// Ends all programs, and starts no more. Returns within the limit, and names
    /// what still runs.
    pub async fn end_all(&self, limit: Duration) -> Vec<(Uuid, Vec<Leftover>)> {
        self.sessions().is_closed = true;
        let mut count = self.0.count.subscribe();
        // One that is starting right now ends itself.
        let starting = count.wait_for(|count| count.starting == 0);
        let _ = timeout(limit / 4, starting).await;
        let (ids, all): (Vec<_>, Vec<_>) = {
            let sessions = self.sessions();
            let each = |(id, entry): (&Uuid, &Entry)| {
                let stopped = SessionState::Ended(How::EngineStopped);
                let _ = entry.stopped.set(stopped);
                (*id, Arc::clone(&entry.running))
            };
            sessions.running.iter().map(each).unzip()
        };
        if all.is_empty() {
            return Vec::new();
        }
        let Ok(handle) = self.handle() else {
            return Vec::new();
        };
        let stopping = handle.spawn(async move {
            let all: Vec<&Running> = all.iter().map(|one| &**one).collect();
            pty::stop_all(all, limit * 5 / 8).await
        });
        // The thread can hang. Then nobody knows what still runs.
        let stopped = timeout(limit * 3 / 4, stopping).await;
        let stopped = stopped.ok().and_then(Result::ok);
        let stopped = stopped.unwrap_or_else(|| {
            let processes = Vec::new();
            vec![Stopped::Left { processes }; ids.len()]
        });
        let left = ids.into_iter().zip(stopped);
        let left = left.filter_map(|(id, stopped)| match stopped {
            Stopped::Gone => None,
            Stopped::Left { processes } => Some((id, processes)),
        });
        let left: Vec<_> = left.collect();
        // Those that did end still have to tell it.
        let most = left.len();
        let ending = count.wait_for(|count| count.running <= most);
        let _ = timeout(Duration::from_millis(500), ending).await;
        left
    }

    /// Nobody waits any more for the end of what `end_all` has left.
    pub fn give_up(&self) {
        self.0.given_up.cancel();
    }

    pub fn given_up(&self) -> &CancellationToken {
        &self.0.given_up
    }

    /// Ends the thread of all sessions, which kills what `end_all` has left. Without this
    /// the process could end first, and nobody would do it any more.
    pub async fn end_thread(&self, limit: Duration) {
        let thread = lock(&self.0.thread).take();
        if let Some(thread) = thread
            && !thread.end(limit).await
        {
            tracing::warn!("the programs in terminals may not have ended");
        }
    }
}

async fn send(commands: &mpsc::Sender<Command>, command: Command) -> Result<(), &'static str> {
    commands.send(command).await.map_err(|_| HAS_ENDED)
}

impl Shared {
    /// Changes how many are running, and with it the budget of each.
    pub fn count_running(&self, sessions: &Sessions) {
        let running = sessions.running.len();
        self.count.send_modify(|count| count.running = running);
        let each = self.history / running.max(1);
        self.budget.send_if_modified(|budget| {
            let is_new = *budget != each;
            *budget = each;
            is_new
        });
    }

    /// `tell` comes before the count, for whoever waits for the end of all. It runs
    /// under the lock, so that whoever hears of the end can start another one.
    pub fn has_ended(&self, id: Uuid, view: Option<Arc<View>>, tell: impl FnOnce()) {
        let mut sessions = lock(&self.sessions);
        let Some(entry) = sessions.running.remove(&id) else {
            return;
        };
        entry.viewers.borrow().tell_all(id, |mail| {
            // Without one, the client keeps what it has.
            mail.view = view.clone().or(mail.view.take());
            mail.has_ended = true;
        });
        sessions.ended.push_back((id, view));
        if sessions.ended.len() > MAX_ENDED {
            sessions.ended.pop_front();
        }
        tell();
        self.count_running(&sessions);
    }
}
