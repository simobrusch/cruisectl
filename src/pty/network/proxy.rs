//! Takes the connections of one sandbox and decides which ones go on.
//!
//! Each step has a proxy of its own, on a thread of its own, so none holds up the
//! engine or another step. It ends with its step.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use super::hello::{self, Hello};
use super::outside::{Outside, connect};
use super::request::{Refusal, target};
use super::{Network, Refusals};

pub(super) const THREAD: &str = "way out";
/// More have to wait until one of these has ended.
const MOST_CONNECTIONS: usize = 64;
/// How long a request may be, in bytes.
const MOST_HEAD: usize = 8 * 1024;
/// How long a program may take for its request, and then for its first message.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);
/// How long a connection may say nothing. An answer of an AI can take its time.
const QUIET: Duration = Duration::from_secs(15 * 60);
/// Before the next try if the system has no room for another connection.
const PAUSE: Duration = Duration::from_millis(100);
const PIECE: usize = 16 * 1024;

/// What a proxy works with.
#[derive(Clone)]
pub(super) struct Rules {
    pub network: Network,
    pub outside: Arc<dyn Outside>,
    pub refusals: Refusals,
    pub patience: Duration,
}

/// The sockets that listen in the sandbox.
pub(super) struct Listeners {
    pub proxy: TcpListener,
    /// For the port of this computer.
    pub local: Option<TcpListener>,
}

/// Runs a proxy until the other side of `ended` is gone.
pub(super) fn start(
    listeners: Listeners,
    rules: Rules,
    ended: oneshot::Receiver<()>,
) -> io::Result<()> {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_io().enable_time().build()?;
    let Listeners { proxy, local } = listeners;
    let context = runtime.enter();
    let proxy = listener(proxy)?;
    let local = local.map(listener).transpose()?;
    drop(context);
    thread::Builder::new().name(THREAD.into()).spawn(move || {
        runtime.block_on(async {
            if let (Some(local), Some(port)) = (local, rules.network.local_port) {
                let refusals = rules.refusals.clone();
                tokio::spawn(serve(local, move |stream| {
                    to_port(stream, port, refusals.clone())
                }));
            }
            tokio::spawn(serve(proxy, move |stream| to_host(stream, rules.clone())));
            let _ = ended.await;
        });
        // Drops all that goes on.
        runtime.shutdown_background();
    })?;
    Ok(())
}

fn listener(listener: TcpListener) -> io::Result<tokio::net::TcpListener> {
    listener.set_nonblocking(true)?;
    tokio::net::TcpListener::from_std(listener)
}

async fn serve<F: Future<Output = ()> + Send + 'static>(
    listener: tokio::net::TcpListener,
    answer: impl Fn(TcpStream) -> F,
) {
    let places = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    loop {
        let Ok(place) = Arc::clone(&places).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let answered = answer(stream);
                tokio::spawn(async move {
                    answered.await;
                    drop(place);
                });
            }
            Err(_) => sleep(PAUSE).await,
        }
    }
}

async fn to_host(mut stream: TcpStream, rules: Rules) {
    let Some((head, rest)) = read_head(&mut stream, rules.patience).await else {
        return;
    };
    let host = target(&head, &rules.network.hosts);
    let connected = match host {
        Ok(host) => connect(&rules.outside, &host)
            .await
            .map(|there| (host, there)),
        Err(refusal) => Err(refusal),
    };
    match connected {
        Ok((host, there)) => {
            if let Err(refusal) = go_on(stream, there, rest, host, rules.patience).await {
                rules.refusals.add(&refusal.to_string());
            }
        }
        Err(refusal) => refuse(&mut stream, &refusal, &rules.refusals).await,
    }
}

/// The request, and what came after it already. `None` if there is none in time.
async fn read_head(stream: &mut TcpStream, patience: Duration) -> Option<(Vec<u8>, Vec<u8>)> {
    const END: &[u8] = b"\r\n\r\n";
    let deadline = Instant::now() + patience;
    let mut head = Vec::new();
    loop {
        let end = head.windows(END.len()).position(|part| part == END);
        if let Some(end) = end {
            let rest = head.split_off(end + END.len());
            return Some((head, rest));
        }
        if head.len() > MOST_HEAD {
            return None;
        }
        let read = timeout_at(deadline, stream.read_buf(&mut head)).await;
        if !read.is_ok_and(|read| read.is_ok_and(|count| count > 0)) {
            return None;
        }
    }
}

/// Says why, since many programs show it.
async fn refuse(stream: &mut TcpStream, refusal: &Refusal, refusals: &Refusals) {
    refusals.add(&refusal.to_string());
    let text = format!("cruisectl: {refusal}.\n");
    let answer = format!(
        "HTTP/1.1 403 {refusal}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{text}",
        text.len()
    );
    let _ = timeout(PATIENCE, async {
        stream.write_all(answer.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
}

/// Checks the first message, and then hands on everything.
async fn go_on(
    mut here: TcpStream,
    mut there: TcpStream,
    mut first: Vec<u8>,
    host: String,
    patience: Duration,
) -> Result<(), Refusal> {
    let deadline = Instant::now() + patience;
    let answer = here.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
    if !timeout_at(deadline, answer)
        .await
        .is_ok_and(|done| done.is_ok())
    {
        return Ok(());
    }
    loop {
        match hello::read(&first, &host) {
            Hello::Right => break,
            Hello::More if first.len() < hello::MOST => {}
            _ => return Err(Refusal::OtherName(host)),
        }
        let read = timeout_at(deadline, here.read_buf(&mut first)).await;
        // It may end without a word.
        if !read.is_ok_and(|read| read.is_ok_and(|count| count > 0)) {
            return Ok(());
        }
    }
    let sent = timeout_at(deadline, there.write_all(&first)).await;
    if sent.is_ok_and(|sent| sent.is_ok()) {
        both_ways(here, there).await;
    }
    Ok(())
}

async fn to_port(here: TcpStream, port: u16, refusals: Refusals) {
    let places: [SocketAddr; 2] = [
        (Ipv4Addr::LOCALHOST, port).into(),
        (Ipv6Addr::LOCALHOST, port).into(),
    ];
    let there = timeout(PATIENCE, TcpStream::connect(&places[..])).await;
    match there {
        Ok(Ok(there)) => both_ways(here, there).await,
        _ => refusals.add(&Refusal::NoLocalPort(port).to_string()),
    }
}

/// Until both sides have said everything, or nobody has said something for long.
async fn both_ways(mut here: TcpStream, mut there: TcpStream) {
    let _ = (here.set_nodelay(true), there.set_nodelay(true));
    let (mut from_here, mut to_here) = here.split();
    let (mut from_there, mut to_there) = there.split();
    let last = Last(Instant::now().into());
    let work = async {
        tokio::join!(
            one_way(&mut from_here, &mut to_there, &last),
            one_way(&mut from_there, &mut to_here, &last)
        );
    };
    tokio::select! {
        () = work => {}
        () = last.quiet() => {}
    }
}

/// When somebody said something last.
struct Last(Mutex<Instant>);

impl Last {
    fn is_now(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    async fn quiet(&self) {
        loop {
            let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if last.elapsed() >= QUIET {
                return;
            }
            sleep_until(last + QUIET).await;
        }
    }
}

async fn one_way(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    last: &Last,
) {
    let mut piece = vec![0; PIECE];
    while let Ok(count @ 1..) = from.read(&mut piece).await {
        last.is_now();
        if to.write_all(&piece[..count]).await.is_err() {
            break;
        }
        last.is_now();
    }
    let _ = to.shutdown().await;
}
