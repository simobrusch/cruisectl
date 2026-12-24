//! Everyone who ends together with a program.
//!
//! What runs in a sandbox can't leave it, so all of it ends. A shell of the user
//! ends like in any terminal: only its session does. What the user detached
//! stays, and that is a session of its own (`setsid`, a server of tmux) or a
//! program that ignores the closed terminal and doesn't use it (`nohup`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::{Pid, Signal};
use tokio::task::spawn_blocking;

use super::Leftover;
#[cfg(not(target_os = "linux"))]
use crate::family::signal_group;
use crate::family::{Family, Process, members};

/// How long a program may take to end after its terminal was closed.
const PATIENCE: Duration = Duration::from_secs(3);
/// The same for an agent that nobody watches, which may still have to tell what
/// it did.
const LONG_PATIENCE: Duration = Duration::from_secs(10);

/// How to send a signal.
pub(super) type Send = fn(&Process, Signal);

#[derive(Clone)]
pub(super) enum Crew {
    Sandbox {
        /// `bwrap`, which leads the session.
        leader: Pid,
        family: Family,
        has_terminal: bool,
    },
    Terminal {
        leader: Pid,
        /// The path of the terminal.
        terminal: PathBuf,
        known: Vec<Process>,
        send: Send,
    },
}

impl Crew {
    /// `mark` is a variable that everything in the sandbox has, and nothing else.
    pub fn in_sandbox(leader: Pid, mark: OsString) -> Self {
        let family = Family::new(leader, mark);
        Self::Sandbox {
            leader,
            family,
            has_terminal: true,
        }
    }

    /// The same for one with pipes that may have to be asked to end.
    pub fn with_pipes(leader: Pid, mark: OsString) -> Self {
        Self::Sandbox {
            leader,
            family: Family::new(leader, mark),
            has_terminal: false,
        }
    }

    pub fn in_terminal(leader: Pid, terminal: PathBuf, send: Send) -> Self {
        Self::Terminal {
            leader,
            terminal,
            known: Vec::new(),
            send,
        }
    }

    pub fn is_sandbox(&self) -> bool {
        matches!(self, Self::Sandbox { .. })
    }

    /// Finds out who is there now. Nobody may have waited for the leader yet,
    /// so that its number, and with it that of the session, is still its own.
    pub async fn look(&mut self) {
        match self {
            Self::Sandbox { family, .. } => family.look_aside().await,
            Self::Terminal {
                leader,
                terminal,
                known,
                ..
            } => {
                let (leader, terminal) = (*leader, terminal.clone());
                let looking = spawn_blocking(move || attached(leader, &terminal));
                match looking.await {
                    Ok(found) => *known = found,
                    Err(_) => tracing::warn!("could not look for the programs of a shell"),
                }
            }
        }
    }

    /// The same for a shell whose session is given up, where nothing can wait.
    pub fn look_at_once(&mut self) {
        if let Self::Terminal {
            leader,
            terminal,
            known,
            ..
        } = self
        {
            *known = attached(*leader, terminal);
        }
    }

    /// Those that `look` has found and that have not ended since.
    pub fn left(&self) -> Vec<Process> {
        match self {
            Self::Sandbox { family, .. } => family.left(),
            Self::Terminal { known, .. } => {
                let left = known.iter().filter(|one| one.is_there());
                left.copied().collect()
            }
        }
    }

    pub fn names_of_left(&self) -> Vec<Leftover> {
        let left = self.left().into_iter();
        let mut left: Vec<_> = left
            .map(|one| Leftover {
                id: one.id.unsigned_abs(),
                name: one.name().unwrap_or_default(),
            })
            .collect();
        left.sort_unstable_by_key(|one| one.id);
        left
    }

    /// How long they may take to end after that.
    pub fn patience(&self) -> Duration {
        if self.is_piped() {
            LONG_PATIENCE
        } else {
            PATIENCE
        }
    }

    fn is_piped(&self) -> bool {
        matches!(
            self,
            Self::Sandbox {
                has_terminal: false,
                ..
            }
        )
    }

    /// Does what the system does when a terminal is closed, or without one, when
    /// somebody presses Ctrl+C. `bwrap` would end everything at once, so it is
    /// left out.
    pub fn ask_to_end(&self) {
        let is_meant = |one: &Process| match self {
            Self::Sandbox {
                leader,
                has_terminal,
                ..
            } => {
                let id = leader.as_raw_nonzero().get();
                let is_program = one.id != id && one.parent != id;
                // Without a terminal, `bwrap` gives it a session of its own.
                is_program && (one.session == id || !has_terminal)
            }
            Self::Terminal { .. } => true,
        };
        let first = if self.is_piped() {
            Signal::INT
        } else {
            Signal::HUP
        };
        // One that was stopped gets the first signal only with the second.
        for signal in [first, Signal::CONT] {
            for one in self.left().iter().filter(|one| is_meant(one)) {
                self.send(one, signal);
            }
        }
    }

    pub fn kill(&self) {
        let left = self.left();
        // Whoever waits for another one would go on as soon as that one has ended,
        // so first all of them stand still.
        for signal in [Signal::STOP, Signal::KILL] {
            for one in &left {
                self.send(one, signal);
            }
        }
        // Nobody can be found there.
        #[cfg(not(target_os = "linux"))]
        if let Self::Terminal { leader, .. } = self {
            signal_group(*leader, Signal::KILL);
        }
    }

    fn send(&self, one: &Process, signal: Signal) {
        match self {
            Self::Sandbox { .. } => one.send(signal),
            Self::Terminal { send, .. } => send(one, signal),
        }
    }
}

/// All in the session of a shell but what the user detached.
fn attached(leader: Pid, terminal: &Path) -> Vec<Process> {
    let mut all = members(leader);
    all.retain(|one| !one.is_detached(terminal));
    all
}
