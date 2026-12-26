mod kept_port;
mod proxy;
mod sandbox;

use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub(crate) use kept_port::KeptPort;

use super::hello::tests::hello;
use super::*;

/// The one listed host, and an address on the internet that nobody here uses.
pub(crate) const HOST: &str = "api.example.com";
pub(crate) const PUBLIC: &str = "192.88.98.1";
const LONG: Duration = Duration::from_secs(30);

/// Plays the internet: all names lead to these addresses, one list after the other,
/// and every address is the same server on this computer.
pub(crate) struct MadeUp {
    names: Mutex<Vec<Vec<IpAddr>>>,
    server: SocketAddr,
    pub connected: Mutex<Vec<SocketAddr>>,
    /// Those that this computer has itself.
    ours: Mutex<Vec<IpAddr>>,
}

impl MadeUp {
    /// The last list counts for all that come later.
    pub fn new(names: &[&[&str]], server: SocketAddr) -> Arc<Self> {
        let address = |text: &&str| text.parse().expect("an address");
        let names = names.iter().rev();
        let names = names.map(|list| list.iter().map(address).collect());
        Arc::new(Self {
            names: Mutex::new(names.collect()),
            server,
            connected: Mutex::default(),
            ours: Mutex::default(),
        })
    }

    /// Lets this computer have this address.
    pub fn has(&self, address: &str) {
        let address = address.parse().expect("an address");
        self.ours.lock().expect("no panic").push(address);
    }

    pub fn connected(&self) -> Vec<String> {
        let all = self.connected.lock().expect("no panic");
        all.iter().map(ToString::to_string).collect()
    }
}

#[async_trait]
impl Outside for MadeUp {
    async fn look_up(&self, _: &str) -> io::Result<Vec<IpAddr>> {
        let mut names = self.names.lock().expect("no panic");
        match names.len() {
            0 => Err(ErrorKind::NotFound.into()),
            1 => Ok(names[0].clone()),
            _ => Ok(names.pop().unwrap_or_default()),
        }
    }

    fn is_ours(&self, address: IpAddr) -> bool {
        self.ours.lock().expect("no panic").contains(&address)
    }

    async fn connect(&self, address: SocketAddr) -> io::Result<TcpStream> {
        self.connected.lock().expect("no panic").push(address);
        TcpStream::connect(self.server).await
    }
}

/// Asks the proxy for this host in bash, says hello to the other one, and shows what
/// comes back.
pub(crate) fn ask(host: &str, named: &str) -> String {
    let bytes = hello(named).into_iter();
    let bytes: String = bytes.map(|byte| format!("\\x{byte:02x}")).collect();
    format!(
        "exec 9<>/dev/tcp/127.0.0.1/${{HTTPS_PROXY##*:}}
         printf 'CONNECT {host}:443 HTTP/1.1\\r\\n\\r\\n{bytes}' >&9
         head -n 3 <&9 | tr -d '\\r'; exec 9<&-"
    )
}

/// A server that sends back all that it gets, after a greeting.
pub(crate) async fn echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = write.write_all(b"welcome\n").await;
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    address
}

/// Whether a proxy still runs in this process.
pub(crate) fn is_a_proxy_there() -> bool {
    let threads = std::fs::read_dir("/proc/self/task").expect("Linux");
    let name = |thread: std::fs::DirEntry| std::fs::read_to_string(thread.path().join("comm"));
    let mut names = threads.flatten().filter_map(|thread| name(thread).ok());
    names.any(|name| name.trim() == super::proxy::THREAD)
}

async fn read_all(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut text = Vec::new();
    let reading = tokio::time::timeout(LONG, stream.read_to_end(&mut text));
    // A connection can also be cut off.
    let _ = reading.await.expect("should end");
    String::from_utf8_lossy(&text).into_owned()
}

#[test]
fn only_names_on_the_internet_are_hosts() {
    let long = format!("{}.example", "a".repeat(64));
    for good in ["example.com", "a-b.c1.example", "xn--bcher-kva.example"] {
        assert!(is_host(good), "{good}");
    }
    for bad in [
        "",
        "localhost",
        "example.com.",
        ".example.com",
        "a..b",
        "*.example.com",
        "127.0.0.1",
        "0x7f.1",
        "::1",
        "Example.com",
        "a b.com",
        "-a.com",
        "a-.com",
        "a_b.com",
        "bücher.example",
        "example.com:443",
        "https://example.com",
        &long,
    ] {
        assert!(!is_host(bad), "{bad}");
    }
}

#[test]
fn many_refusals_do_not_fill_the_memory() {
    let refusals = Refusals::default();
    for number in 0..1000 {
        refusals.add(&format!("host {}", number / 2));
    }
    let all = refusals.all();
    assert_eq!((all.len(), all[1].as_str()), (MOST_REFUSALS, "host 1"));
}
