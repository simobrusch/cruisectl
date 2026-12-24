//! Takes the connections of one sandbox and decides which ones go on.
//!
//! Each step has a proxy of its own, on a thread of its own, so none holds up the
//! engine or another step. It ends with its step.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use rustix::process::{Resource, getrlimit};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use super::hello::{self, Hello};
use super::outside::{Outside, connect};
use super::request::{Refusal, target};
use super::{Network, Refusals};

pub(super) const THREAD: &str = "way out";
/// Of one step. More have to wait until one of these has ended.
const MOST_CONNECTIONS: usize = 64;
/// Of all steps together, if the system allows many open files.
const MOST_TOGETHER: usize = 1024;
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
    /// The places for connections that all steps share.
    pub together: Arc<Semaphore>,
}

/// For all steps of this process.
pub(super) fn together() -> Arc<Semaphore> {
    static ALL: LazyLock<Arc<Semaphore>> =
        LazyLock::new(|| Arc::new(Semaphore::new(most_together())));
    Arc::clone(&ALL)
}

/// Each connection takes two open files of the engine. At least half of them stay for
/// all else, such as the database.
pub(super) fn most_together() -> usize {
    let limit = getrlimit(Resource::Nofile).current;
    let limit = limit.and_then(|limit| usize::try_from(limit).ok());
    limit.map_or(MOST_TOGETHER, |limit| (limit / 4).clamp(1, MOST_TOGETHER))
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
                let together = Arc::clone(&rules.together);
                tokio::spawn(serve(local, together, move |stream| {
                    to_port(stream, port, refusals.clone())
                }));
            }
            let together = Arc::clone(&rules.together);
            let answer = move |stream| to_host(stream, rules.clone());
            tokio::spawn(serve(proxy, together, answer));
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
    together: Arc<Semaphore>,
    answer: impl Fn(TcpStream) -> F,
) {
    let places = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    loop {
        let place = Arc::clone(&places).acquire_owned().await;
        // Whoever waits for a connection has a place already, so each step gets one.
        let shared = Arc::clone(&together).acquire_owned().await;
        let (Ok(place), Ok(shared)) = (place, shared) else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let answered = answer(stream);
                tokio::spawn(async move {
                    answered.await;
                    drop((place, shared));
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

/// Checks the first messages, and then hands on everything.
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
    let Some(size) = read_hello(&mut here, &mut first, &host, deadline).await? else {
        return Ok(());
    };
    // What came too early has to wait until the server has said whether that counts.
    let mut rest = first.split_off(size);
    let begun = timeout(patience, async {
        there.write_all(&first).await?;
        let mut answer = Vec::new();
        let asks_again = loop {
            if there.read_buf(&mut answer).await? == 0 {
                break false;
            }
            if let Some(asks_again) = hello::asks_again(&answer) {
                break asks_again;
            }
        };
        here.write_all(&answer).await?;
        io::Result::Ok(asks_again)
    });
    let asks_again = match begun.await {
        Ok(Ok(asks_again)) => asks_again,
        Ok(Err(_)) => return Ok(()),
        Err(_) => return Err(Refusal::NoAnswer(host)),
    };
    let begin = Begin {
        rest,
        host: asks_again.then_some(host),
        patience,
    };
    both_ways(here, there, Some(begin)).await
}

/// What the program sends after its first message.
struct Begin {
    /// What it has sent already.
    rest: Vec<u8>,
    /// If the server wants another first message, the host that it has to name.
    host: Option<String>,
    patience: Duration,
}

impl Begin {
    /// Hands it on, and checks a second first message. Whether all goes on.
    async fn pass(
        mut self,
        here: &mut (impl AsyncRead + Unpin),
        there: &mut (impl AsyncWrite + Unpin),
    ) -> Result<bool, Refusal> {
        let deadline = Instant::now() + self.patience;
        if let Some(host) = self.host {
            loop {
                while let Some(size) = hello::passes(&self.rest) {
                    let after = self.rest.split_off(size);
                    if !send(there, &self.rest, deadline).await {
                        return Ok(false);
                    }
                    self.rest = after;
                }
                if !self.rest.is_empty() && !hello::may_pass(&self.rest) {
                    break;
                }
                if !more(here, &mut self.rest, deadline).await {
                    return Ok(false);
                }
            }
            let second = read_hello(here, &mut self.rest, &host, deadline).await?;
            if second.is_none() {
                return Ok(false);
            }
        }
        Ok(send(there, &self.rest, deadline).await)
    }
}

/// Reads until the first message is complete, and says how long it is. `None` if the
/// program ends without a word or takes too long.
async fn read_hello(
    here: &mut (impl AsyncRead + Unpin),
    bytes: &mut Vec<u8>,
    host: &str,
    deadline: Instant,
) -> Result<Option<usize>, Refusal> {
    loop {
        match hello::read(bytes, host) {
            Hello::Right(size) => return Ok(Some(size)),
            Hello::More if bytes.len() < hello::MOST => {}
            _ => return Err(Refusal::OtherName(host.into())),
        }
        if !more(here, bytes, deadline).await {
            return Ok(None);
        }
    }
}

async fn more(here: &mut (impl AsyncRead + Unpin), bytes: &mut Vec<u8>, deadline: Instant) -> bool {
    let read = timeout_at(deadline, here.read_buf(bytes)).await;
    read.is_ok_and(|read| read.is_ok_and(|count| count > 0))
}

async fn send(there: &mut (impl AsyncWrite + Unpin), bytes: &[u8], deadline: Instant) -> bool {
    let sent = timeout_at(deadline, there.write_all(bytes)).await;
    sent.is_ok_and(|sent| sent.is_ok())
}

async fn to_port(here: TcpStream, port: u16, refusals: Refusals) {
    let places: [SocketAddr; 2] = [
        (Ipv4Addr::LOCALHOST, port).into(),
        (Ipv6Addr::LOCALHOST, port).into(),
    ];
    let there = timeout(PATIENCE, TcpStream::connect(&places[..])).await;
    match there {
        Ok(Ok(there)) => {
            // Without a beginning nothing is refused.
            let _ = both_ways(here, there, None).await;
        }
        _ => refusals.add(&Refusal::NoLocalPort(port).to_string()),
    }
}

/// Until both sides have said everything, or nobody has said something for long. What
/// the server says goes on while the beginning is checked, since both could wait for
/// each other otherwise.
async fn both_ways(
    mut here: TcpStream,
    mut there: TcpStream,
    begin: Option<Begin>,
) -> Result<(), Refusal> {
    let _ = (here.set_nodelay(true), there.set_nodelay(true));
    let (mut from_here, mut to_here) = here.split();
    let (mut from_there, mut to_there) = there.split();
    let last = Last(Instant::now().into());
    let up = async {
        let goes_on = match begin {
            Some(begin) => begin.pass(&mut from_here, &mut to_there).await?,
            None => true,
        };
        if goes_on {
            one_way(&mut from_here, &mut to_there, &last).await;
        } else {
            let _ = to_there.shutdown().await;
        }
        Ok(())
    };
    let down = async {
        one_way(&mut from_there, &mut to_here, &last).await;
        Ok(())
    };
    tokio::select! {
        done = async { tokio::try_join!(up, down) } => done.map(|_| ()),
        () = last.quiet() => Ok(()),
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
