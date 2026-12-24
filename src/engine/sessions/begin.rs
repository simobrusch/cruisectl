//! The start and the end of one session.

use std::sync::{Arc, OnceLock, Weak};

use jiff::Timestamp;
use tokio::sync::{mpsc, watch};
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
use crate::domain::{How, SessionState};
use crate::pty::{self, Launch, Leftover, Running, Stopped};
use crate::terminal::{Colors, Screen, Size};

/// Lines above the screen of each session, if they fit into the budget.
const SCROLLBACK: usize = 5_000;
/// What may wait for a session that is busy.
const MAX_COMMANDS: usize = 32;

const TOO_MANY: &str = "32 sessions are running already. End one of them first.";
const ENDING: &str = "The engine is stopping, so no session starts any more.";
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
    let notes = running
        .left_out()
        .iter()
        .map(|name| format!("The agent didn't get the variable {name}, because it holds a login."));
    let told = Told {
        state: SessionState::Running { quiet_since: None },
        since: Timestamp::now(),
        notes: notes.collect(),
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
    told: Arc<watch::Sender<Told>>,
    stopped: Arc<OnceLock<How>>,
    /// The thread ends when nobody else has it.
    shared: Weak<Shared>,
}

impl Ending {
    async fn follow(self, worker: Worker) {
        let ended: Result<End, _> = tokio::spawn(worker.run()).await;
        let (state, view) = match ended {
            Ok((state, view)) => (state, Some(view)),
            Err(_) => (SessionState::Failed(CRASHED.into()), None),
        };
        // Also ends what is still there after a crash.
        let left = match self.running.stop().await {
            Stopped::Gone => Vec::new(),
            Stopped::Left { processes } => vec![left_note(&processes)],
        };
        let state = self
            .stopped
            .get()
            .map_or(state, |how| SessionState::Ended(*how));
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
