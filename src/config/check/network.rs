//! The checks for what the tests and agents of a repo may reach.

use toml::de::DeTable;

use super::Checker;
use crate::pty::{FIRST_LOCAL_PORT, Network, PROXY_PORT, is_host};

impl Checker<'_> {
    pub(super) fn network(&mut self, repo: &DeTable<'_>) -> Network {
        let mut hosts = Vec::new();
        for (written, at) in self.texts(repo, "package_servers") {
            let host = written.to_ascii_lowercase();
            if is_host(&host) {
                hosts.push(host);
            } else {
                let message = format!(
                    "\"{written}\" is not the name of a server on the internet. Write only the \
                     name, like registry.npmjs.org."
                );
                self.report(at, message);
            }
        }
        Network {
            hosts,
            local_port: self.local_port(repo),
        }
    }

    fn local_port(&mut self, repo: &DeTable<'_>) -> Option<u16> {
        let value = repo.get("local_port")?;
        let at = value.span().start;
        let port = self.as_written(repo, "local_port");
        let port = port.filter(|_| value.get_ref().as_integer().is_some());
        let port = port.and_then(|port| port.parse().ok());
        match port.filter(|port| *port >= FIRST_LOCAL_PORT) {
            Some(PROXY_PORT) => {
                let message = format!(
                    "\"local_port\" can't be {PROXY_PORT}, which cruisectl needs itself. Use \
                     another one."
                );
                self.report(at, message);
                None
            }
            Some(port) => Some(port),
            None => {
                let message = format!(
                    "\"local_port\" must be a number from {FIRST_LOCAL_PORT} to {}.",
                    u16::MAX
                );
                self.report(at, message);
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
