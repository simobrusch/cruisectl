//! Types shared by the database, the engine, the socket and the UI.
//!
//! Nothing here does I/O or reads a clock.
//!
//! The database keeps most of these types as JSON. If a change makes old rows
//! unreadable, a migration has to empty the cache, which is only a copy. The
//! action log is never emptied, so [`LogEntry`] must always read old entries.

mod account;
mod action;
mod attention;
mod checks;
mod clean;
mod details;
mod merging;
mod pr;
mod rich;
mod run;
mod run_index;
mod running;
mod session;
mod snapshot;
mod spot;
mod story;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod samples;

pub use account::JiraAccount;
pub use action::{Action, Choice, FieldAnswer, FieldAsk, confirmation, sprint_question};
pub use attention::{
    ItemRef, WorkItem, WorkList, is_done, is_mergeable, is_unstarted, newest_sessions, work_list,
};
pub use checks::{Check, CheckState, Need, Required, Sha, newest};
pub use clean::{
    AiRemark, Answered, Cleanliness, Evidence, Flaw, Gap, NextStep, RemarkId, RemarkKind,
    cleanliness,
};
pub use details::{Attachment, Linked, RichComment, StoryDetails, Unread};
pub use merging::{
    MergeBlock, MergeFacts, MergeQueue, MergeState, MergeStatus, ReviewDecision, Rule, merge_state,
};
pub use pr::{FileChange, Pr, PrId, Review, Verdict};
pub use rich::{Block, Span};
pub use run::{Job, Run, RunState};
pub use run_index::RunIndex;
pub use session::{How, Session, SessionState, Shell, Wants, Why};
pub use snapshot::{
    Actor, BoardKind, Column, Denied, LogEntry, Pause, Right, Snapshot, Sprint, Stage, list_name,
};
pub use spot::{Spot, ranked};
pub use story::{Comment, IssueId, Person, Readiness, Status, StatusId, Story, StoryKey};

// What the readers of GitHub's texts give.
mod finding;
mod hunk;
mod input;

pub use finding::{FilePlace, Finding, LineKind, LogLine, Source};
pub use hunk::{Hunk, Row, RowKind};
pub use input::{Given, Input, InputKind};
