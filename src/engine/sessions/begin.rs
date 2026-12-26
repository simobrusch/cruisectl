//! The start and the end of one session.

use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::{mpsc, watch};
use tokio::time::sleep;
use uuid::Uuid;

use super::pace::Turn;
use super::painter::Painter;
use super::signals::Signals;
use super::terminals::{Entry, Shared, lock};
use super::viewers::Viewers;
use super::watch::Watch;
use super::worker::{End, Output, Worker};
use super::{MAX_SESSIONS, Told, pty_size};
use crate::clean::clean;
use crate::domain::SessionState;
use crate::pty::{self, Launch, Leftover, Running, Stopped};
use crate::terminal::{Colors, Screen, Size};

/// Lines above the screen of each session, if they fit into the budget.
const SCROLLBACK: usize = 5_000;
/// What may wait for a session that is busy.
const MAX_COMMANDS: usize = 32;
/// Between two looks at what a program could not reach.
const PAUSE: Duration = Duration::from_secs(1);
/// So many of these are named. The program chooses their names.
const MOST_BLOCKED: usize = 3;

const TOO_MANY: &str = "32 sessions are running already. End one of them first.";
pub const ENDING: &str = "The engine is stopping, so no session starts any more.";
pub const CRASHED: &str =
    "Something went wrong with it in cruisectl, so it was stopped. Please report this.";

/// What a new session needs to begin.
pub struct Start {
    pub id: Uuid,
    /// Only agents can stall, and only they fail with a code.
    pub is_agent: bool,
    pub launch: Launch,
    pub size: Size,
    pub colors: Colors,
}

/// Counts a session that is starting.
pub struct Place(Arc<Shared>);

impl Place {
    pub fn take(shared: &Arc<Shared>) -> Result<Self, String> {
        let sessions = lock(&shared.sessions);
        if sessions.is_closed {
            return Err(ENDING.into());
        }
        let count = *shared.count.borrow();
        if count.starting + count.running >= MAX_SESSIONS {
            return Err(TOO_MANY.into());
        }
        shared.count.send_modify(|count| count.starting += 1);
        Ok(Self(Arc::clone(shared)))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.count.send_modify(|count| count.starting -= 1);
    }
}

/// Runs on the thread of the terminals.
pub async fn begin(place: Place, start: Start) -> Result<watch::Receiver<Told>, String> {
    let Start {
        id,
        is_agent,
        mut launch,
        size,
        colors,
    } = start;
    let shared = Arc::clone(&place.0);
    let mut screen = Screen::new(size, SCROLLBACK);
    screen.set_colors(colors);
    launch.size = pty_size(screen.program_size());
    let folder = is_agent.then(|| launch.folder.clone());
    let started = tokio::task::spawn_blocking(move || pty::start(launch)).await;
    let running = started.map_err(|_| CRASHED.to_string())?;
    let running = Arc::new(running.map_err(|error| error.to_string())?);
    let notes = running.left_out().iter().map(|name| {
        format!("The agent doesn't use your proxy in {name}, so it may not reach its service.")
    });
    let notes: Vec<String> = notes.collect();
    let told = Told {
        state: SessionState::Running { quiet_since: None },
        since: Timestamp::now(),
        notes: notes.clone(),
        unwatched_since: None,
    };
    let (told, news) = watch::channel(told);
    let told = Arc::new(told);
    let (commands, orders) = mpsc::channel(MAX_COMMANDS);
    let viewers = watch::Sender::new(Viewers::default());
    let stopped = Arc::new(OnceLock::new());
    let mut budget = shared.budget.subscribe();
    // It can be smaller than the one of a new screen.
    budget.mark_changed();
    let worker = Worker {
        id,
        is_shell: !is_agent,
        running: Arc::clone(&running),
        screen,
        commands: orders,
        viewers: viewers.subscribe(),
        budget,
        told: Arc::clone(&told),
        watch: Watch::new(shared.patience, folder),
        painter: Painter::new(),
        signals: Signals::default(),
        output: Output::new(Turn::new(shared.busy.clone())),
        is_broken: false,
        #[cfg(test)]
        steps: shared.steps.clone(),
    };
    let entry = Entry {
        running: Arc::clone(&running),
        commands,
        viewers,
        stopped: Arc::clone(&stopped),
    };
    let is_closed = {
        let mut sessions = lock(&shared.sessions);
        if !sessions.is_closed {
            sessions.running.insert(id, entry);
            shared.count_running(&sessions);
        }
        sessions.is_closed
    };
    if is_closed {
        let _ = running.stop().await;
        return Err(ENDING.into());
    }
    let ending = Ending {
        id,
        running,
        notes,
        told,
        stopped,
        shared: Arc::downgrade(&shared),
    };
    tokio::spawn(ending.follow(worker));
    Ok(news)
}

/// What is left to do when a session has ended, even if its worker crashed.
struct Ending {
    id: Uuid,
    running: Arc<Running>,
    /// What was said at its start.
    notes: Vec<String>,
    told: Arc<watch::Sender<Told>>,
    stopped: Arc<OnceLock<SessionState>>,
    /// The thread ends when nobody else has it.
    shared: Weak<Shared>,
}

impl Ending {
    async fn follow(self, worker: Worker) {
        let mut work = tokio::spawn(worker.run());
        let ended: Result<End, _> = loop {
            tokio::select! {
                ended = &mut work => break ended,
                () = sleep(PAUSE) => self.tell_blocked(),
            }
        };
        let (state, view) = match ended {
            Ok((state, view)) => (state, Some(view)),
            Err(_) => (SessionState::Failed(CRASHED.into()), None),
        };
        // Also ends what is still there after a crash.
        let left = match self.running.stop().await {
            Stopped::Gone => Vec::new(),
            Stopped::Left { processes } => vec![left_note(&processes)],
        };
        self.tell_blocked();
        let state = self.stopped.get().cloned().unwrap_or(state);
        let tell = || {
            self.told.send_modify(|told| {
                told.set(state, None);
                told.notes.extend(left);
            });
        };
        match self.shared.upgrade() {
            Some(shared) => shared.has_ended(self.id, view, tell),
            None => tell(),
        }
    }
}

impl Ending {
    /// A program that can't reach a server often says something else, or nothing.
    fn tell_blocked(&self) {
        let blocked = blocked_note(&self.running.blocked());
        self.told.send_if_modified(|told| {
            let notes: Vec<_> = self.notes.iter().cloned().chain(blocked).collect();
            let is_new = told.notes != notes;
            told.notes = notes;
            is_new
        });
    }
}

pub(super) fn blocked_note(blocked: &[String]) -> Option<String> {
    let mut all = blocked
        .iter()
        .take(MOST_BLOCKED)
        .cloned()
        .collect::<Vec<_>>();
    if blocked.len() > MOST_BLOCKED {
        all.push(format!("{} more", blocked.len() - MOST_BLOCKED));
    }
    (!all.is_empty()).then(|| format!("It could not reach everything: {}.", all.join(", ")))
}

/// A program chooses the name of its process.
pub fn left_note(processes: &[Leftover]) -> String {
    if processes.is_empty() {
        return "Some of its programs may still run.".into();
    }
    let names = processes
        .iter()
        .map(|one| format!("{} ({})", clean(&one.name), one.id));
    let names: Vec<_> = names.collect();
    format!("Could not end {}. It may still run.", names.join(", "))
}
