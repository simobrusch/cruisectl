//! The checks for what the tests and agents of a repo may reach.

use toml::de::DeTable;

use super::Checker;
use crate::pty::Network;

impl Checker<'_> {
    pub(super) fn network(&mut self, repo: &DeTable<'_>) -> Network {
        let _ = repo;
        Network::default()
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
