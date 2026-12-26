//! A port of this computer for a test that needs to know it beforehand.

use std::net::{Ipv4Addr, SocketAddr};
use std::os::fd::OwnedFd;

use rustix::net::sockopt::set_socket_reuseaddr;
use rustix::net::{AddressFamily, SocketType, bind, getsockname, socket};

/// Nobody listens there. As long as this lives, the system gives the port to nobody who
/// wants just any. Whoever asks for exactly this one can still listen there. If a test
/// only looked for a free one and let it go, the next one could be the same.
pub struct KeptPort(OwnedFd);

impl KeptPort {
    pub fn new() -> Self {
        let kept = socket(AddressFamily::INET, SocketType::STREAM, None).expect("a socket");
        // Two can only share a port if both want that. All listeners of Rust do.
        set_socket_reuseaddr(&kept, true).expect("should set");
        bind(&kept, &SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind");
        Self(kept)
    }

    pub fn address(&self) -> SocketAddr {
        let address = getsockname(&self.0).expect("an address");
        address.try_into().expect("an address of the network")
    }
}
