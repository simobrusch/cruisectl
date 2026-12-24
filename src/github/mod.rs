//! Talks to GitHub, and reads what it delivers as text.
//!
//! The input is untrusted and can be huge or broken. The readers of texts do no
//! I/O and have limits, and their results hold no codes that a terminal would
//! obey. Strings in the answers of the [`Client`] are still as GitHub sent them.

mod budget;
mod client;
mod error;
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
mod pages;
mod patch;
mod shape;
mod workflow_file;
mod writing;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod tests;

pub use budget::{Api, Pace};
pub use client::{Answer, Client, Fresh};
pub use error::Failed;
pub use first_error::{Annotation, Level, first_error};
pub use found::{Denied, Found, Missing};
pub use log_text::log_lines;
pub use login::{Abilities, Connected, Source, Token, TokenKind, connect, connect_first};
pub use logs::LogPart;
pub use mentions::{Mention, Place, mentions};
pub use patch::{BadPatch, patch};
pub use workflow_file::{BadWorkflow, inputs};
