//! What a new story starts with, and the stories that aren't in Jira yet.
//!
//! A [`Template`] comes from a file of the user, from Jira or from cruisectl.
//! A [`Draft`] is a story in the making; the [`DraftStore`] keeps it on disk.
//! A [`StoryEdit`] is a change of a story of Jira, kept by the [`EditStore`].
//!
//! A [`PostDraft`] is a comment or logged time, kept by the [`PostStore`].
//!
//! These functions read or write files, so they block. Async code runs them in
//! `spawn_blocking`: [`Template::load`], [`DraftStore::save`],
//! [`DraftStore::all`], [`DraftStore::created`], [`DraftStore::remove`],
//! [`DraftStore::discard_unreadable`], [`DraftStore::finished`] and
//! [`DraftStore::remember`], and those of [`EditStore`], [`PostStore`] and [`Texts`].
//! The rest only computes.
//!
//! Drafts hold what the user typed, letter by letter. Clean it before showing.

mod ai;
mod aside;
mod draft;
mod editing;
mod edits;
mod file;
mod finished;
mod head;
mod hints;
mod keep;
mod order;
mod plan;
mod posts;
mod record;
mod recover;
mod remove;
mod sections;
mod stage;
mod store;
mod template;
mod texts;
mod wait;

#[cfg(test)]
pub(crate) use ai::note_hash;
pub use ai::{AiAnswer, AiPart, EPIC};
pub use aside::Aside;
pub use draft::{Draft, Saved};
pub use editing::{EditedPost, EditedText, EditorFile, EditorFiles, LeftText, LeftTexts, LoneFile};
pub use edits::{EditState, EditStore, StoryEdit};
pub use file::{TemplateFile, TemplateProblem};
pub use finished::Finished;
pub use hints::TextProblem;
pub use plan::CopyReason;
pub use posts::{PostDraft, PostState, PostStore, PostTry};
pub use remove::Removal;
pub use sections::Section;
pub use stage::{DraftStage, SEARCH_DELAY};
pub use store::{DraftError, DraftStore, Drafts, UnreadableDraft};
pub use template::{Sources, Template};
pub use texts::Texts;

#[cfg(test)]
mod reading_tests;
