//! Talks to GitHub, and reads what it delivers as text.
//!
//! The input is untrusted and can be huge or broken. The readers of texts do no
//! I/O and have limits, and their results hold no codes that a terminal would
//! obey. Strings in the answers of the [`Client`] are still as GitHub sent them.

mod budget;
mod changes;
mod client;
mod cloud;
mod deeds;
mod deployments;
mod error;
mod failure;
mod first_error;
mod found;
mod gh;
mod graphql;
mod keys;
mod line;
mod log_text;
mod login;
mod logs;
mod memory;
mod mentions;
mod merge_plan;
mod now;
mod one;
mod pages;
mod patch;
mod prs;
mod reader;
mod repos;
mod rules;
mod runs;
mod shape;
mod signal;
mod talk;
mod texts;
mod workflow_file;
mod workflows;
mod writing;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
pub(crate) mod tests;

pub use budget::{Api, Pace};
pub use client::{Answer, Client, Fresh};
pub use cloud::GitHubCloud;
pub use error::Failed;
pub use first_error::{Annotation, Level, first_error};
pub use found::{Denied, Found, Missing};
pub use log_text::log_lines;
pub use login::{Abilities, Connected, Connecting, Source, Token, TokenKind, Wanted, connect};
pub use logs::LogPart;
pub use mentions::{Mention, Place, mentions};
pub use patch::{BadPatch, patch};
pub use reader::{Hands, Reader};
pub use repos::Watched;
pub use runs::{JobsDue, ReadRuns, RunRound, Runs, RunsDue};
pub use workflow_file::{BadWorkflow, inputs};
#[cfg(test)]
pub(crate) use {gh::Gh, login::connect_as};
