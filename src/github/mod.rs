//! Reads what GitHub delivers as text. Nothing here does I/O.
//!
//! The input is untrusted and can be huge or broken. Every reader has limits,
//! and results hold no codes that a terminal would obey.

mod first_error;
mod log_text;
mod mentions;
mod patch;
mod workflow_file;

#[cfg(test)]
mod random_tests;

pub use first_error::{Annotation, Level, first_error};
pub use log_text::log_lines;
pub use mentions::{Mention, Place, mentions};
pub use patch::{BadPatch, patch};
pub use workflow_file::{BadWorkflow, inputs};
