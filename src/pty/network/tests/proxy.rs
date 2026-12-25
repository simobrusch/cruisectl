//! The proxy alone, without a sandbox around those who ask it.

use tokio::sync::oneshot;
use tokio::time::timeout;

use rustix::process::{Resource, getrlimit};
use tokio::sync::Semaphore;

use super::super::hello::tests::answer;
use super::super::places::most_shared;
use super::super::proxy::{Listeners, Rules, start};
use super::*;

struct Proxy {
    address: SocketAddr,
    refusals: Refusals,
    end: Option<oneshot::Sender<()>>,
}

impl Proxy {
    fn new(outside: Arc<MadeUp>) -> Self {
        Self::patient(outside, LONG)
    }

    fn patient(outside: Arc<MadeUp>, patience: Duration) -> Self {
        Self::sharing(outside, patience, &Arc::new(Semaphore::new(100)))
    }

    fn sharing(outside: Arc<MadeUp>, patience: Duration, shared: &Arc<Semaphore>) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("an address");
        let refusals = Refusals::default();
        let rules = Rules {
            network: Network {
                hosts: vec![HOST.into()],
                local_port: None,
            },
            outside,
            refusals: refusals.clone(),
            patience,
            shared: Arc::clone(shared),
        };
        let listeners = Listeners {
            proxy: listener,
            local: None,
        };
        let (end, ended) = oneshot::channel();
        start(listeners, rules, ended).expect("a thread");
        Self {
            address,
            refusals,
            end: Some(end),
        }
    }

    async fn send(&self, text: &[u8]) -> TcpStream {
        let mut stream = TcpStream::connect(self.address).await.expect("connect");
        stream.write_all(text).await.expect("should send");
        stream
    }

    /// Asks for this host and says hello to the other one.
    async fn open(&self, host: &str, named: &str) -> TcpStream {
        let ask = format!("CONNECT {host}:443 HTTP/1.1\r\n\r\n");
        self.send(&[ask.as_bytes(), &hello(named)].concat()).await
    }

    /// All that comes back until the end.
    async fn answer(&self, host: &str) -> String {
        let mut stream = self.open(host, host).await;
        let _ = stream.shutdown().await;
        read_all(&mut stream).await
    }
}

const OPENED: &str = "HTTP/1.1 200 Connection established\r\n\r\n";

#[tokio::test]
async fn a_listed_host_is_reached_in_both_directions() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let proxy = Proxy::new(Arc::clone(&outside));
    let mut stream = proxy.open(HOST, HOST).await;
    stream.write_all(b"and more").await.expect("should send");
    stream.shutdown().await.expect("should close");
    let mut all = Vec::new();
    stream.read_to_end(&mut all).await.expect("should read");
    let expected = [OPENED.as_bytes(), b"welcome\n", &hello(HOST), b"and more"].concat();
    assert_eq!(all, expected);
    assert_eq!(outside.connected(), [format!("{PUBLIC}:443")]);
    assert!(proxy.refusals.all().is_empty());
}

#[tokio::test]
async fn a_host_that_is_not_listed_is_never_looked_for() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let proxy = Proxy::new(Arc::clone(&outside));
    let answer = proxy.answer("evil.example").await;
    assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
    let why = "evil.example isn't on the list of allowed hosts";
    assert!(
        answer.ends_with(&format!("cruisectl: {why}.\n")),
        "{answer}"
    );
    assert_eq!(proxy.refusals.all(), [why]);
    assert!(outside.connected().is_empty());
}

#[tokio::test]
async fn a_name_that_points_to_this_computer_is_refused() {
    for address in [
        "127.0.0.1",
        "0.0.0.0",
        "::1",
        "::",
        "::ffff:127.0.0.1",
        "::127.0.0.1",
        "64:ff9b::7f00:1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "::ffff:169.254.169.254",
        "100.100.100.200",
        "fe80::1",
        "fd00:ec2::254",
        "224.0.0.1",
        "ff02::1",
        "255.255.255.255",
    ] {
        let outside = MadeUp::new(&[&[address]], echo().await);
        let proxy = Proxy::new(Arc::clone(&outside));
        let answer = proxy.answer(HOST).await;
        assert!(answer.starts_with("HTTP/1.1 403 "), "{address}: {answer}");
        assert!(proxy.refusals.all()[0].contains("isn't on the internet"));
        assert!(outside.connected().is_empty(), "{address}");
    }
}

/// The name is public when it is looked up first, and leads to this computer when
/// somebody looks again.
#[tokio::test]
async fn an_address_that_changes_after_the_check_is_refused() {
    let names: [&[&str]; 2] = [&["127.0.0.1", PUBLIC], &["127.0.0.1"]];
    let outside = MadeUp::new(&names, echo().await);
    let proxy = Proxy::new(Arc::clone(&outside));
    assert!(proxy.answer(HOST).await.contains("welcome"));
    let checked = [format!("{PUBLIC}:443")];
    assert_eq!(outside.connected(), checked);
    assert!(proxy.answer(HOST).await.contains("isn't on the internet"));
    assert_eq!(outside.connected(), checked);
}

#[tokio::test]
async fn a_host_that_can_not_be_reached_is_named() {
    // Nobody listens there any more.
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("an address")
    };
    let proxy = Proxy::new(MadeUp::new(&[&[PUBLIC]], closed));
    assert!(proxy.answer(HOST).await.contains("could not be reached"));
    let proxy = Proxy::new(MadeUp::new(&[], closed));
    assert!(proxy.answer(HOST).await.contains("could not be found"));
}

/// Many hosts can share one address, and one of them could belong to anybody.
#[tokio::test]
async fn another_host_behind_the_same_address_is_refused() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let proxy = Proxy::new(outside);
    let mut stream = proxy.open(HOST, "evil.example").await;
    let answer = read_all(&mut stream).await;
    // Not even the greeting of the server.
    assert_eq!(answer, OPENED);
    let refused = proxy.refusals.all();
    assert!(
        refused.len() == 1 && refused[0].contains(HOST),
        "{refused:?}"
    );

    let ask = format!("CONNECT {HOST}:443 HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n");
    let mut stream = proxy.send(ask.as_bytes()).await;
    assert_eq!(read_all(&mut stream).await, OPENED);
}

/// A server that wants another first message, and then sends back what it gets after
/// the first one.
async fn asking_again() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut first = vec![0; hello(HOST).len()];
                let _ = stream.read_exact(&mut first).await;
                // It can come in pieces, also after it is clear what it says.
                let answer = answer(true);
                let (one, two) = answer.split_at(answer.len() - 1);
                let _ = stream.write_all(one).await;
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = stream.write_all(two).await;
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    address
}

/// What programs send before the second message: a piece without a meaning, and data
/// that came too early.
const BEFORE: &[u8] = &[20, 3, 3, 0, 1, 1, 23, 3, 3, 0, 2, 9, 9];

#[tokio::test]
async fn a_second_first_message_may_name_no_other_host() {
    let outside = MadeUp::new(&[&[PUBLIC]], asking_again().await);
    for before in [&[][..], BEFORE] {
        for waits in [true, false] {
            let proxy = Proxy::new(Arc::clone(&outside));
            let mut stream = proxy.open(HOST, HOST).await;
            if waits {
                let mut begin = vec![0; OPENED.len() + answer(true).len()];
                stream.read_exact(&mut begin).await.expect("it is open");
            }
            let second = [before, &hello("evil.example")].concat();
            stream.write_all(&second).await.expect("should send");
            // The server would send it back.
            let rest = read_all(&mut stream).await;
            assert!(!rest.contains("evil"), "{waits}");
            let refused = proxy.refusals.all();
            assert!(refused.len() == 1 && refused[0].contains(HOST), "{waits}");
        }
    }
}

#[tokio::test]
async fn a_server_may_ask_for_a_second_first_message() {
    let outside = MadeUp::new(&[&[PUBLIC]], asking_again().await);
    let proxy = Proxy::new(outside);
    let mut stream = proxy.open(HOST, HOST).await;
    let mut begin = vec![0; OPENED.len() + answer(true).len()];
    stream.read_exact(&mut begin).await.expect("it is open");
    assert!(begin.ends_with(&answer(true)));
    let second = [BEFORE, &hello(HOST), b"and more"].concat();
    for byte in &second {
        stream.write_all(&[*byte]).await.expect("should send");
    }
    stream.shutdown().await.expect("should close");
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).await.expect("should read");
    assert_eq!(rest, second);
    assert!(proxy.refusals.all().is_empty());
}

/// Opens this many connections, one after the other.
async fn open_many(proxy: &Proxy, count: usize) -> Vec<TcpStream> {
    let mut open = Vec::new();
    for _ in 0..count {
        let mut stream = proxy.open(HOST, HOST).await;
        assert!(is_answered(&mut stream, LONG).await, "{}", open.len());
        open.push(stream);
    }
    open
}

async fn is_answered(stream: &mut TcpStream, patience: Duration) -> bool {
    let mut begin = [0; OPENED.len() + 8];
    let reading = timeout(patience, stream.read_exact(&mut begin)).await;
    reading.is_ok_and(|read| read.is_ok())
}

/// Nobody else may use up the open files of the engine.
#[tokio::test]
async fn all_steps_together_have_a_limit() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let places = Arc::new(Semaphore::new(4));
    let new = || Proxy::sharing(Arc::clone(&outside), LONG, &places);
    let (one, two) = (new(), new());
    // Each has some of its own, and one takes all others.
    let _first = open_many(&one, 16 + 4).await;
    let _second = open_many(&two, 16).await;
    let mut next = two.open(HOST, HOST).await;
    assert!(!is_answered(&mut next, Duration::from_millis(200)).await);
    // The end of a step makes room for the others.
    drop(one);
    assert!(is_answered(&mut next, LONG).await);
}

#[tokio::test]
async fn greedy_steps_leave_room_for_another() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let places = Arc::new(Semaphore::new(32));
    let new = || Proxy::sharing(Arc::clone(&outside), LONG, &places);
    let greedy = [new(), new(), new()];
    let mut open = Vec::new();
    for proxy in &greedy {
        for _ in 0..100 {
            open.push(proxy.open(HOST, HOST).await);
        }
    }
    // As much as they get.
    assert!(is_answered(&mut open[0], LONG).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let honest = new();
    open_many(&honest, 16).await;
}

#[test]
fn most_open_files_stay_for_the_engine() {
    let limit = getrlimit(Resource::Nofile).current.expect("a limit");
    let most = u64::try_from(most_shared()).expect("a number");
    // Each connection has two.
    assert!((8..=limit / 8).contains(&most), "{most} of {limit}");
}

/// Then another program on it could be reached.
#[tokio::test]
async fn a_public_address_of_this_computer_is_refused() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    outside.has(PUBLIC);
    let proxy = Proxy::new(Arc::clone(&outside));
    assert!(proxy.answer(HOST).await.contains("isn't on the internet"));
    assert!(outside.connected().is_empty());
}

#[tokio::test]
async fn a_request_has_a_limit() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let proxy = Proxy::new(Arc::clone(&outside));
    let mut stream = proxy.send(&vec![b'a'; 9 * 1024]).await;
    assert_eq!(read_all(&mut stream).await, "");

    let hasty = Proxy::patient(outside, Duration::from_millis(100));
    for begin in [
        "",
        "CONNECT ",
        &format!("CONNECT {HOST}:443 HTTP/1.1\r\n\r\n"),
    ] {
        let mut stream = hasty.send(begin.as_bytes()).await;
        let answer = read_all(&mut stream).await;
        assert!(answer.is_empty() || answer == OPENED, "{answer}");
    }
}

/// Those that say nothing keep nobody out for long.
#[tokio::test]
async fn too_many_connections_have_to_wait() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let proxy = Proxy::new(outside);
    let mut open = Vec::new();
    for _ in 0..64 {
        let mut stream = proxy.open(HOST, HOST).await;
        let mut begin = [0; OPENED.len() + 8];
        stream.read_exact(&mut begin).await.expect("it is open");
        open.push(stream);
    }
    let mut next = proxy.open(HOST, HOST).await;
    let short = Duration::from_millis(200);
    assert!(timeout(short, next.read(&mut [0; 8])).await.is_err());
    open.pop();
    let read = timeout(LONG, next.read(&mut [0; 8])).await;
    assert_eq!(read.expect("it goes on").expect("should read"), 8);
}

#[tokio::test]
async fn the_end_of_the_proxy_closes_everything() {
    let outside = MadeUp::new(&[&[PUBLIC]], echo().await);
    let mut proxy = Proxy::new(outside);
    let mut stream = proxy.open(HOST, HOST).await;
    let mut begin = [0; OPENED.len()];
    stream.read_exact(&mut begin).await.expect("it is open");
    proxy.end = None;
    read_all(&mut stream).await;
    let is_closed = async { while TcpStream::connect(proxy.address).await.is_ok() {} };
    timeout(LONG, is_closed).await.expect("nobody listens");
}
