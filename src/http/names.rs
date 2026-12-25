//! Looks up host names without holding up the end of the program.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::thread;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::sync::oneshot;

pub(crate) type Lookup = fn(&str) -> io::Result<Vec<SocketAddr>>;

pub(crate) struct Names(pub Lookup);

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = self.0;
        Box::pin(async move {
            let found = look_up(lookup, name.as_str().into()).await?;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

pub(crate) async fn look_up(lookup: Lookup, name: String) -> io::Result<Vec<SocketAddr>> {
    let (answer, found) = oneshot::channel();
    // The system can take long and can't be interrupted. The end of a runtime waits
    // for its own blocking threads, but not for this one.
    thread::Builder::new().spawn(move || {
        // Nobody listens any more if the request was given up.
        let _ = answer.send(lookup(&name));
    })?;
    found.await.map_err(io::Error::other)?
}

/// What an error says if a name only leads into a network of its own.
pub(super) const NOT_PUBLIC: &str = "this name leads into a private network";

/// Looks up names that somebody else chose, and leaves out every address that
/// isn't on the internet.
pub(crate) struct PublicNames(pub Lookup);

impl Resolve for PublicNames {
    fn resolve(&self, name: Name) -> Resolving {
        let found = Names(self.0).resolve(name);
        Box::pin(async move {
            let public: Vec<_> = found.await?.filter(|found| is_public(found.ip())).collect();
            if public.is_empty() {
                return Err(io::Error::other(NOT_PUBLIC).into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

/// Whether this address belongs to the internet, and not to a network of its own.
pub(crate) fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let is_special = match address.octets() {
        // The last two once led to other networks, and are a service inside of each
        // machine of Azure.
        [0 | 240.., ..]
        | [192, 0, 0, _]
        | [198, 18 | 19, ..]
        | [192, 88, 99, _]
        | [168, 63, 129, 16] => true,
        // Shared by the customers of a provider.
        [100, second, ..] => second & 0xc0 == 64,
        _ => false,
    };
    !(is_special
        || address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_documentation()
        || address.is_multicast())
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let inside = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    match address.segments() {
        // Some have an older address inside, which is where they lead.
        [0, 0, 0, 0, 0, 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            inside(high, low)
        }
        [0x2002, high, low, ..] => inside(high, low),
        // Parts with a use of their own, also some with an older address inside.
        [0x2001, 0..0x200 | 0xdb8, ..] | [0x3fff, 0..0x1000, ..] => false,
        // Only this part belongs to the internet.
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

/// Asks the system. The port comes from the address of the request.
pub(crate) fn system(name: &str) -> io::Result<Vec<SocketAddr>> {
    Ok((name, 0).to_socket_addrs()?.collect())
}
