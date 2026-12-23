//! Looks up host names without holding up the end of the program.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs};
use std::thread;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::sync::oneshot;

pub(crate) type Lookup = fn(&str) -> io::Result<Vec<SocketAddr>>;

pub(crate) struct Names(pub Lookup);

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = self.0;
        Box::pin(async move {
            let (answer, found) = oneshot::channel();
            // The system can take long and can't be interrupted. The end of a
            // runtime waits for its own blocking threads, but not for this one.
            thread::Builder::new().spawn(move || {
                // Nobody listens any more if the request was given up.
                let _ = answer.send(lookup(name.as_str()));
            })?;
            let found = found.await??;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// Asks the system. The port comes from the address of the request.
pub(crate) fn system(name: &str) -> io::Result<Vec<SocketAddr>> {
    Ok((name, 0).to_socket_addrs()?.collect())
}
