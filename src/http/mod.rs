//! What the clients of Jira and GitHub share.

pub(crate) mod address;
pub(crate) mod aside;
pub(crate) mod login;
pub(crate) mod names;
pub(crate) mod outdated;
pub(crate) mod text;
pub(crate) mod turns;
pub(crate) mod wait;
pub(crate) mod web;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
