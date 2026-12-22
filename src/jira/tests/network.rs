//! The real client, with everything outside of this computer replaced.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::Proxy;
use tokio::runtime::Builder;
use tokio::time::timeout;

use super::*;
use crate::jira::error::Failure;
use crate::jira::names::Lookup;
use crate::jira::web::{causes, from_words};

fn nowhere(_: &str) -> io::Result<Vec<SocketAddr>> {
    Err(io::Error::other("Temporary failure in name resolution"))
}

fn unknown(_: &str) -> io::Result<Vec<SocketAddr>> {
    Err(io::Error::other(
        "failed to lookup address information: Name or service not known",
    ))
}

fn stuck(_: &str) -> io::Result<Vec<SocketAddr>> {
    thread::sleep(Duration::from_secs(5));
    nowhere("")
}

/// What reading and writing end with.
async fn errors(web: &Web) -> [PortError; 2] {
    let base = web.site(SITE).expect("a site");
    let client = Client::new(web.clone(), base, EMAIL, &Secret::new(TOKEN));
    let read = client.get::<Named>(STORY, &[]).await;
    let written = client.send(Method::PUT, STORY, &json!({})).await;
    [
        read.expect_err("should fail"),
        written.expect_err("should fail"),
    ]
}

#[tokio::test]
async fn an_unknown_site_is_told_from_being_offline() {
    let web = |lookup: Lookup| Web::real(lookup, None);

    let offline = errors(&web(nowhere)).await;
    let wrong = errors(&web(unknown)).await;

    assert_eq!(offline, [PortError::Offline, PortError::Offline]);
    let text = "Your Jira site wasn't found. Check its name in your settings, and your connection.";
    let refused = || PortError::Refused(text.into());
    assert_eq!(wrong, [refused(), refused()]);
}

/// The words are those of rustls 0.23 for a certificate that nobody knows.
#[test]
fn an_unknown_certificate_is_told_from_being_offline() {
    let cause = io::Error::other("invalid peer certificate: UnknownIssuer");
    let error = io::Error::other(cause);
    let offline = io::Error::other("connection refused");

    let found = from_words(&causes(&error));

    assert_eq!(found, Some(Failure::Certificate));
    assert_eq!(from_words(&causes(&offline)), None);
}

/// Answers two connections in this way, and returns its address and what it got
/// from each.
fn proxy(talk: fn(&mut TcpStream) -> io::Result<Vec<u8>>) -> (SocketAddr, Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("should listen");
    let address = listener.local_addr().expect("an address");
    let (sender, received) = channel();
    thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("should accept");
            sender
                .send(talk(&mut stream).expect("should talk"))
                .expect("send");
        }
    });
    (address, received)
}

fn read_some(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; 4096];
    let count = stream.read(&mut bytes)?;
    bytes.truncate(count);
    Ok(bytes)
}

fn http_refusal(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let request = read_some(stream)?;
    stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")?;
    Ok(request)
}

/// Takes everyone in version 5, but then answers with this code.
fn socks(stream: &mut TcpStream, code: u8) -> io::Result<Vec<u8>> {
    let hello = read_some(stream)?;
    stream.write_all(&[5, 0])?;
    let request = read_some(stream)?;
    stream.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])?;
    // What the client says to the other side, or nothing if it's gone.
    let more = read_some(stream).unwrap_or_default();
    Ok([hello, request, more].concat())
}

fn through(scheme: &str, address: SocketAddr, names: Lookup) -> Web {
    let proxy = Proxy::all(format!("{scheme}://{address}")).expect("a proxy");
    Web::real(names, Some(proxy))
}

fn assert_no_login(received: &[u8]) {
    let text = String::from_utf8_lossy(received);
    for part in [TOKEN, EMAIL, LOGIN.trim_start_matches("Basic ")] {
        assert!(!text.contains(part), "{part} is in {text}");
    }
}

#[tokio::test]
async fn a_proxy_that_refuses_is_named() {
    let (http, asked) = proxy(http_refusal);
    let (socks, _asked) = proxy(|stream| socks(stream, 2));

    let http = errors(&through("http", http, unknown)).await;
    let socks = errors(&through("socks5h", socks, unknown)).await;

    let text = "Your proxy couldn't connect to Jira. Check the name of your Jira site in your \
                settings, and the proxy in HTTPS_PROXY or ALL_PROXY.";
    let refused = || PortError::Refused(text.into());
    assert_eq!(http, [refused(), refused()]);
    assert_eq!(socks, [refused(), refused()]);
    for request in asked {
        assert_no_login(&request);
    }
}

#[tokio::test]
async fn a_proxy_that_is_not_there_means_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("should listen");
    let address = listener.local_addr().expect("an address");
    drop(listener);

    for scheme in ["http", "socks5h"] {
        let errors = errors(&through(scheme, address, unknown)).await;
        assert_eq!(errors, [PortError::Offline, PortError::Offline], "{scheme}");
    }
}

/// With `socks5h` the proxy looks up the name, so nobody asks for it here.
#[tokio::test]
async fn a_socks_proxy_gets_the_name_but_not_the_login() {
    let (address, received) = proxy(|stream| socks(stream, 0));

    errors(&through("socks5h", address, |name| {
        panic!("asked for {name}")
    }))
    .await;

    let received: Vec<_> = received.iter().collect();
    assert_eq!(received.len(), 2);
    // Connect to a name, with its length before and the port 443 after it.
    let length = u8::try_from(SITE.len()).expect("short");
    let request = [
        &[5, 1, 0, 3, length],
        SITE.as_bytes(),
        &443_u16.to_be_bytes(),
    ]
    .concat();
    for bytes in received {
        let mut parts = bytes.windows(request.len());
        let start = parts.position(|part| part == request);
        let next = start.expect("a connect request") + request.len();
        // The start of a TLS handshake.
        assert!(bytes[next..].starts_with(&[0x16, 0x03]), "{bytes:?}");
        assert_no_login(&bytes);
    }
}

#[tokio::test]
async fn a_socks_proxy_without_names_needs_them_from_us() {
    let nobody = SocketAddr::from(([127, 0, 0, 1], 9));

    let wrong = errors(&through("socks5", nobody, unknown)).await;
    let offline = errors(&through("socks5", nobody, nowhere)).await;

    let text = "Your Jira site wasn't found. Check its name in your settings, and your connection.";
    let refused = || PortError::Refused(text.into());
    assert_eq!(wrong, [refused(), refused()]);
    assert_eq!(offline, [PortError::Offline, PortError::Offline]);
}

/// The runtime waits for its blocking calls, and the engine for the runtime.
#[test]
fn a_stuck_name_lookup_does_not_delay_the_end() {
    let runtime = Builder::new_current_thread().enable_all().build();
    let runtime = runtime.expect("a runtime");
    let web = Web::real(stuck, None);
    let start = Instant::now();

    let asked = runtime.block_on(async { timeout(Duration::from_millis(100), errors(&web)).await });
    drop(runtime);

    assert!(asked.is_err(), "it was still looking");
    let took = start.elapsed();
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[tokio::test]
async fn the_real_client_refuses_plain_http() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("should listen");
    listener.set_nonblocking(true).expect("should set");
    let address = listener.local_addr().expect("an address");
    let url = format!("http://{address}/").parse().expect("url");
    let web = Web::real(nowhere, None);

    let request = Request::new(Method::GET, url);
    let sent = timeout(Duration::from_millis(500), web.send(request)).await;

    assert!(sent.expect("should end at once").is_err());
    let arrived = listener.accept().map_err(|error| error.kind());
    assert_eq!(arrived.err(), Some(io::ErrorKind::WouldBlock));
}
