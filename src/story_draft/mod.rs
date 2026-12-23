//! What a new story starts with, and the stories that aren't in Jira yet.
//!
//! A [`Template`] comes from a file of the user, from Jira or from cruisectl.
//! A [`Draft`] is a story in the making; the [`DraftStore`] keeps it on disk.
//!
//! These functions read or write files, so they block. Async code runs them in
//! `spawn_blocking`: [`Template::load`], [`DraftStore::save`],
//! [`DraftStore::all`], [`DraftStore::created`], [`DraftStore::remove`] and
//! [`DraftStore::discard_unreadable`]. The rest only computes.
//!
//! Drafts hold what the user typed, letter by letter. Clean it before showing.

mod draft;
mod file;
mod head;
mod hints;
mod keep;
mod plan;
mod record;
mod recover;
mod remove;
mod sections;
mod stage;
mod store;
mod template;

pub use draft::{Draft, Saved};
pub use file::{TemplateFile, TemplateProblem};
pub use hints::TextProblem;
pub use plan::CopyReason;
pub use remove::Removal;
pub use sections::Section;
pub use stage::{DraftStage, SEARCH_DELAY};
pub use store::{DraftError, DraftStore, Drafts, UnreadableDraft};
pub use template::{Sources, Template};

#[cfg(test)]
mod reading_tests;
