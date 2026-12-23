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
mod criteria;
mod details;
mod entries;
mod merging;
mod new_story;
mod plain;
mod pr;
mod ready;
mod rich;
mod run;
mod run_index;
mod running;
mod session;
mod snapshot;
mod spot;
mod story;
mod unsaved;
pub mod weakened;
pub mod work;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod samples;

pub use account::JiraAccount;
pub(crate) use account::cloud_site;
pub use action::{Action, Choice, FieldAnswer, FieldAsk, confirmation, sprint_question};
pub use attention::{
    ItemRef, WorkItem, WorkList, is_done, is_mergeable, is_unstarted, newest_sessions, work_list,
};
pub use checks::{Check, CheckState, Need, Required, Sha, newest};
pub use clean::{
    AiRemark, Answered, Cleanliness, Evidence, Flaw, Gap, NextStep, RemarkId, RemarkKind,
    cleanliness,
};
pub use criteria::{CriteriaReading, criteria, has_definition_of_done, pieces, read_criteria};
pub use details::{Attachment, Linked, RichComment, StoryDetails, Unread};
pub use entries::{Entries, valid_line, valid_row};
pub use merging::{
    MergeBlock, MergeFacts, MergeQueue, MergeState, MergeStatus, ReviewDecision, Rule, merge_state,
};
pub use new_story::{Created, FormField, FormKind, NewStory, StoryForm, cannot_fill_in, is_empty};
pub use plain::{line as plain_line, plain, row as plain_row};
pub use pr::{FileChange, Pr, PrId, Review, Verdict};
pub use ready::{Fingerprint, LeftOut, ReadyAnswer, ReadyBy, ReadyRecord};
pub use rich::{
    Block, CUT_NOTE, FILE, IMAGE, LINK, Missing, Span, SpanKind, address_beside, is_cut, missing,
    short_address,
};
pub use run::{Job, Run, RunState};
pub use run_index::RunIndex;
pub use session::{How, Session, SessionState, Shell, Wants, Why};
pub use snapshot::{
    Actor, BoardKind, Column, Denied, LogEntry, Pause, Right, Snapshot, Sprint, Stage, list_name,
};
pub use spot::{Spot, ranked};
pub use story::{Comment, IssueId, Person, Readiness, Status, StatusId, Story, StoryKey};
pub use unsaved::{
    FoundText, StoryAnswer, StoryInput, StoryPage, StoryRequest, Typing, Unsaved, UnsavedStage,
    start_of,
};

// What the readers of GitHub's texts give.
mod finding;
mod hunk;
mod input;

pub use finding::{FilePlace, Finding, LineKind, LogLine, Source};
pub use hunk::{Hunk, Row, RowKind};
pub use input::{Given, Input, InputKind};
