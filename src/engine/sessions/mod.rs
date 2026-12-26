//! The programs that run in terminals: coding agents and the user's shells.
//!
//! One thread has all of them, each with its emulator. The clients never get
//! what a program writes, only the rows that changed.
//!
//! What a session shows or gets typed in belongs to the user alone. It never goes
//! to the log, to the database or into the text of an error.

mod begin;
mod desk;
mod news;
mod own;
mod pace;
mod painter;
pub mod running;
mod signals;
mod status;
mod terminals;
mod viewers;
mod watch;
mod worker;

#[cfg(test)]
pub(in crate::engine) mod tests;

use jiff::Timestamp;

use crate::domain::SessionState;
use crate::{pty, terminal};

pub use desk::Desk;
pub use own::Own;
pub use running::NewSession;
pub use terminals::Terminals;
pub use viewers::Client;

/// At the same time.
pub const MAX_SESSIONS: usize = 32;

const TOO_LONG: &str = "Nothing was sent, because it is longer than 64 KiB.";
const BROKEN: &str = "cruisectl couldn't show it any more, so it was stopped. Please report this.";

/// What a session tells the engine about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub state: SessionState,
    pub since: Timestamp,
    /// What the user should know besides.
    pub notes: Vec<String>,
    /// Since when nothing shows whether an agent gets on, and its files are too
    /// many to look at.
    pub unwatched_since: Option<Timestamp>,
}

impl Told {
    /// Returns whether that is news. The time stays if only the details change.
    fn set(&mut self, state: SessionState, unwatched_since: Option<Timestamp>) -> bool {
        let is_new = self.unwatched_since != unwatched_since;
        self.unwatched_since = unwatched_since;
        self.set_state(state) || is_new
    }

    fn set_state(&mut self, state: SessionState) -> bool {
        if self.state == state {
            return false;
        }
        if std::mem::discriminant(&self.state) != std::mem::discriminant(&state) {
            self.since = Timestamp::now();
        }
        self.state = state;
        true
    }
}

fn pty_size(size: terminal::Size) -> pty::Size {
    pty::Size {
        rows: size.rows,
        columns: size.columns,
    }
}
