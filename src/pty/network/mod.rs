//! The only way out of a sandbox.
//!
//! A sandbox has a network of its own with nothing in it. If something in there may
//! reach a service, it finds a proxy at [`PROXY_PORT`] of its own computer. Nobody in the
//! sandbox runs that: a helper of ours makes the listening socket before the agent
//! starts, hands it to the engine, and ends. So the agent can talk to the proxy, but
//! it has nothing that leads anywhere else.
//!
//! The proxy takes only encrypted connections to the hosts on the list of this step.
//! It looks up the name itself, refuses every address that isn't on the internet,
//! and connects to the address that it has checked. The name inside of the
//! connection has to be the same, since many hosts can share one address. That also
//! counts for the second first message that a server can ask for.
//!
//! **A host on the list can still receive data.** The proxy can't look into the
//! connections.

mod hello;
mod outside;
mod places;
mod proxy;
mod request;
mod way_out;

use std::sync::{Arc, Mutex, PoisonError};

pub(crate) use outside::{Internet, Outside};
pub use way_out::open_network;
pub(super) use way_out::{Open, WayOut};

/// Where the proxy listens in the sandbox. The system gives this port to nobody who
/// doesn't ask for it by its number.
pub const PROXY_PORT: u16 = 61_217;
/// Programs of users can't listen below, but services of the system do.
pub const FIRST_LOCAL_PORT: u16 = 1024;
/// How many different refusals are kept. A program could try any number.
const MOST_REFUSALS: usize = 20;

/// What a program in the sandbox may reach. By default nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// Exactly these, on port 443. Those that aren't [`is_host`] are never reached.
    pub hosts: Vec<String>,
    /// A port of this computer, such as that of a database for tests. In the sandbox
    /// it has the same number.
    pub local_port: Option<u16>,
}

impl Network {
    /// The variables that show programs the way to the proxy. Servers in the
    /// sandbox itself are reached without it.
    pub(super) fn variables(&self) -> Vec<(String, String)> {
        if self.hosts.is_empty() {
            return Vec::new();
        }
        let proxy = format!("http://127.0.0.1:{PROXY_PORT}");
        let mut all = Vec::new();
        for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
            all.push((name.into(), proxy.clone()));
            all.push((name.to_ascii_lowercase(), proxy.clone()));
        }
        for name in ["NO_PROXY", "no_proxy"] {
            all.push((name.into(), "localhost,127.0.0.1,::1".into()));
        }
        all
    }

    fn is_closed(&self) -> bool {
        self.hosts.is_empty() && self.local_port.is_none()
    }
}

/// Whether this can be the name of a host on the internet, in lowercase. An address
/// is none, and neither is a pattern.
pub fn is_host(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_right = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        !part.is_empty()
            && part.len() <= 63
            && part.chars().all(is_right)
            && !part.starts_with('-')
            && !part.ends_with('-')
    };
    let last = name.rsplit('.').next().unwrap_or_default();
    name.len() <= 253
        && name.contains('.')
        && name.split('.').all(is_part)
        && last.starts_with(|c: char| c.is_ascii_lowercase())
}

/// What the proxy didn't let through, as short sentences without a full stop. They
/// are safe to show, but a program can ask for any name.
#[derive(Clone, Default)]
pub(crate) struct Refusals(Arc<Mutex<Vec<String>>>);

impl Refusals {
    fn add(&self, text: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() < MOST_REFUSALS && !all.iter().any(|one| one == text) {
            all.push(text.into());
        }
    }

    pub fn all(&self) -> Vec<String> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.clone()
    }
}

#[cfg(test)]
pub(crate) mod tests;
