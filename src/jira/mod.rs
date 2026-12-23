//! Talks to Jira Cloud over HTTP.

pub mod adf;
mod board;
mod client;
mod clock;
mod cloud;
mod cursor;
mod details;
mod error;
mod lists;
mod login;
mod names;
mod reading;
mod rights;
mod round;
mod stories;
mod thread;
mod wait;
mod web;
mod wire;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

pub use board::{BoardChoice, boards};
pub use client::{Answer, Client};
pub use cloud::JiraCloud;
pub(crate) use login::connect_over;
pub use login::{connect, secret_forms};
pub use rights::{Rights, rights};
pub(crate) use web::Web;
