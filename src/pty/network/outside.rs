//! The way of the proxy to a host on the internet.

use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::request::Refusal;
use crate::http::names::{self, is_public};

const HTTPS: u16 = 443;
/// How long the system may look for a name.
const LOOKUP: Duration = Duration::from_secs(20);
/// How long one address may take to answer, and how many of them are tried.
const ANSWER: Duration = Duration::from_secs(10);
const MOST_ADDRESSES: usize = 4;

/// What the proxy needs of the world. Tests have one of their own.
#[async_trait]
pub(crate) trait Outside: Send + Sync {
    /// All addresses of this name, whatever they are.
    async fn look_up(&self, host: &str) -> io::Result<Vec<IpAddr>>;

    /// Whether this computer has the address itself.
    fn is_ours(&self, address: IpAddr) -> bool {
        is_ours(address)
    }

    /// Only called with addresses that were checked.
    async fn connect(&self, address: SocketAddr) -> io::Result<TcpStream>;
}

pub(crate) struct Internet;

#[async_trait]
impl Outside for Internet {
    async fn look_up(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        let found = names::look_up(names::system, host.into()).await?;
        Ok(found.into_iter().map(|address| address.ip()).collect())
    }

    async fn connect(&self, address: SocketAddr) -> io::Result<TcpStream> {
        TcpStream::connect(address).await
    }
}

/// Connects to this host, which is on the list. The name is looked up once, so that
/// it can't lead elsewhere after the check.
pub(super) async fn connect(outside: &Arc<dyn Outside>, host: &str) -> Result<TcpStream, Refusal> {
    let found = timeout(LOOKUP, outside.look_up(host)).await;
    let found = found.ok().and_then(Result::ok).unwrap_or_default();
    if found.is_empty() {
        return Err(Refusal::NotFound(host.into()));
    }
    let may_reach = |one: &IpAddr| is_public(*one) && !outside.is_ours(*one);
    let mut may = found.into_iter().filter(may_reach).peekable();
    if may.peek().is_none() {
        return Err(Refusal::NotPublic(host.into()));
    }
    for address in may.take(MOST_ADDRESSES) {
        let connecting = outside.connect(SocketAddr::new(address, HTTPS));
        if let Ok(Ok(stream)) = timeout(ANSWER, connecting).await {
            return Ok(stream);
        }
    }
    Err(Refusal::NoAnswer(host.into()))
}

/// An address of this computer can also be a public one. Then the system would use the same one as the sender. This sends nothing.
fn is_ours(address: IpAddr) -> bool {
    let any: IpAddr = match address {
        IpAddr::V4(_) => [0; 4].into(),
        IpAddr::V6(_) => [0; 16].into(),
    };
    let sender = UdpSocket::bind((any, 0)).and_then(|socket| {
        socket.connect((address, HTTPS))?;
        socket.local_addr()
    });
    sender.is_ok_and(|sender| sender.ip() == address)
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn the_addresses_of_this_computer_are_known() {
        assert!(is_ours(Ipv4Addr::LOCALHOST.into()));
        assert!(!is_ours(Ipv4Addr::new(192, 88, 98, 1).into()));
        // There may be no such network here.
        let _ = is_ours(Ipv6Addr::LOCALHOST.into());
    }
}
