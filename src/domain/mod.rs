//! Types shared by the database, the engine, the socket and the UI.
//!
//! Nothing here does I/O or reads a clock.
//!
//! The database keeps most of these types as JSON. If a change makes old rows
//! unreadable, a migration has to empty the cache, which is only a copy. The
//! action log is never emptied, so [`LogEntry`] must always read old entries.

mod action;
mod attention;
mod pr;
mod run;
mod run_index;
mod session;
mod snapshot;
mod story;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
pub(crate) mod samples;

pub use action::{Action, confirmation, sprint_question};
pub use attention::{
    ItemRef, WorkItem, WorkList, is_done, is_mergeable, is_unstarted, newest_sessions, work_list,
};
pub use pr::{FileChange, Pr, PrId, Review, Verdict};
pub use run::{Job, Run, RunState};
pub use run_index::RunIndex;
pub use session::{Session, SessionState};
pub use snapshot::{Actor, LogEntry, Snapshot, Sprint};
pub use story::{Comment, Person, Readiness, Story, StoryKey};
