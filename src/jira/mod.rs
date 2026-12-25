//! Talks to Jira Cloud over HTTP.

pub mod adf;
mod board;
mod client;
mod cloud;
mod comment;
mod create;
mod cursor;
mod details;
mod edit;
mod error;
mod fields;
mod limit;
mod lists;
mod login;
mod memory;
mod moves;
mod outline;
mod own;
mod places;
mod post;
mod post_text;
mod rank;
mod reading;
mod refusal;
mod rights;
mod round;
mod sprint_changes;
mod sprint_contents;
mod sprints;
mod stories;
mod take_back;
mod thread;
mod wait;
mod web;
mod wire;
mod worklog;
mod writer;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

pub(crate) use self::edit::local;
pub(crate) use crate::http::web::Web;
pub use board::{BoardChoice, boards};
pub use client::{Answer, Client};
pub use cloud::JiraCloud;
pub(crate) use limit::Limit;
pub(crate) use login::connect_over;
pub use login::{connect, secret_forms};
pub use memory::Memory;
pub use post_text::{PostText, opened, post_text};
pub(crate) use refusal::refused;
pub use rights::{Rights, rights};
pub(crate) use writer::Writer;
