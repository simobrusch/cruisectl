//! Talks to Jira Cloud over HTTP.

pub mod adf;
mod client;
mod error;
mod login;
mod names;
mod wait;
mod web;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

pub use client::{Answer, Client};
pub use login::{connect, secret_forms};
