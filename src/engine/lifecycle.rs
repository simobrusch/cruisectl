//! The start and the end of the engine process.

use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};

use super::blocking::within;
use super::lock::{Lock, LockError};
use super::server::Server;
use super::socket::Socket;
use super::{Engine, log};
use crate::cli::Service;
use crate::config::Config;
use crate::jira::secret_forms;
use crate::paths::{Paths, Profile, SocketTooLong};
use crate::ports::Ports;
use crate::secrets::{Keyring, Secret, SecretStore, encoded_forms, from_env};
use crate::store::{Store, StoreError};

const SERVICES: [Service; 2] = [Service::Jira, Service::Github];
/// A locked keyring can wait for its owner. The start must not, since the UI
/// gives up on an engine that takes too long.
const KEYRING_LIMIT: Duration = Duration::from_secs(2);
/// How long one call may take that blocks its thread, such as one to the
/// database, the keyring or to Git.
pub(crate) const BLOCKING_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("The engine is already running.")]
    AlreadyRunning,
    #[error("The demo and real data must not mix. Please report this.")]
    NotTheDemo,
    #[error(transparent)]
    SocketTooLong(#[from] SocketTooLong),
    #[error("Could not prepare the engine's folders: {0}. Check their permissions.")]
    Folders(io::Error),
    #[error("Could not use {}: {source}. Check the folder and its permissions.", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("Could not start the engine: {0}. Try again.")]
    Runtime(io::Error),
    #[error(transparent)]
    Lock(#[from] LockError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn file_error(path: &Path) -> impl FnOnce(io::Error) -> EngineError {
    let path = path.to_path_buf();
    |source| EngineError::File { path, source }
}

/// Runs the engine of one profile until someone stops it. Brings its own Tokio
/// runtime, so it must not be called from another one.
pub fn run_engine(paths: &Paths, ports: Ports, demo: bool) -> Result<(), EngineError> {
    // A demo deletes its database, so it must never get the paths of real data.
    if demo != (paths.profile == Profile::demo()) {
        return Err(EngineError::NotTheDemo);
    }
    paths.check_socket()?;
    paths.create_dirs().map_err(EngineError::Folders)?;
    let lock = Lock::take(&paths.lock)?.ok_or(EngineError::AlreadyRunning)?;
    let tokens = tokens(paths, demo);
    log::start(&paths.log_dir, hidden(paths, demo, &tokens)).map_err(file_error(&paths.log_dir))?;
    log_panics();
    tracing::info!("engine {} started", env!("CARGO_PKG_VERSION"));
    let result = run_holding(lock, BLOCKING_LIMIT, async |lock| {
        serve(paths, lock, ports, demo).await
    });
    match &result {
        Ok(()) => tracing::info!("engine stopped"),
        Err(error) => tracing::error!("{error}"),
    }
    result
}

/// Lets go of the lock last, since tasks that are still there can have the
/// database open. The end of the runtime ends them all, except calls that block
/// a thread: those get `limit` to end. If one takes longer, it may still change
/// the database, so the lock stays until the system releases it with the end of
/// the process.
fn run_holding(
    lock: Lock,
    limit: Duration,
    work: impl AsyncFnOnce(&Lock) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let runtime = Builder::new_current_thread().enable_all().build();
    let runtime = runtime.map_err(EngineError::Runtime)?;
    let result = runtime.block_on(work(&lock));
    // Nothing can end a `spawn_blocking` call from outside, such as one that
    // waits for a disk that hangs or for a locked keyring. The end of the
    // process does.
    let start = Instant::now();
    runtime.shutdown_timeout(limit);
    // Tokio does not tell, but it only gives up after the whole limit.
    if start.elapsed() >= limit {
        tracing::warn!("something still runs, so the lock stays until the process ends");
        mem::forget(lock);
    }
    result
}

async fn serve(paths: &Paths, lock: &Lock, ports: Ports, demo: bool) -> Result<(), EngineError> {
    let end_signal = end_signal().map_err(EngineError::Runtime)?;
    if demo {
        delete_database(&paths.database)?;
    }
    let store = Store::open(&paths.database)?;
    let server = Server::new(Engine::new(ports, store, demo));
    let mut socket = Socket::open(paths, lock).map_err(file_error(&paths.runtime_dir))?;
    tokio::select! {
        () = server.run(&mut socket, demo) => {}
        name = end_signal => tracing::info!("got {name}"),
    }
    // More signals change nothing from here on: they are caught but not read,
    // and the end has its own time limits. The socket goes first, so that nobody
    // finds one that leads nowhere.
    socket.close();
    server.close().await;
    Ok(())
}

/// The tokens of this process. This is the only place that asks the keyring, as
/// it can be slow. A demo leaves it alone.
fn tokens(paths: &Paths, demo: bool) -> Vec<(Service, Secret)> {
    let env = |name: &str| std::env::var(name).ok();
    let from_env = |service| Some((service, from_env(service, &env)?));
    let mut tokens: Vec<_> = SERVICES.into_iter().filter_map(from_env).collect();
    if !demo {
        let keyring = Keyring::new(paths.profile.name());
        tokens.extend(stored(keyring, KEYRING_LIMIT));
    }
    tokens
}

/// The tokens in all their forms, to keep them out of the log.
fn hidden(paths: &Paths, demo: bool, tokens: &[(Service, Secret)]) -> Vec<Secret> {
    all_forms(&jira_email(paths, demo), tokens)
}

/// Empty for a demo, which leaves the settings alone, and if there is none. The forms of the token still cover the end of every
/// login then.
fn jira_email(paths: &Paths, demo: bool) -> String {
    if demo {
        return String::new();
    }
    // Mistakes in the settings are for others to report.
    let config = Config::load(&paths.config_file).ok();
    let jira = config.and_then(|config| config.jira);
    jira.map_or_else(String::new, |jira| jira.email)
}

fn all_forms(email: &str, tokens: &[(Service, Secret)]) -> Vec<Secret> {
    let forms = |(service, token): &(Service, Secret)| match service {
        Service::Jira => secret_forms(email, token),
        Service::Github => encoded_forms(token),
    };
    tokens.iter().flat_map(forms).collect()
}

/// The tokens that the store hands out within the time limit for all of them.
fn stored(store: impl SecretStore + Send + 'static, limit: Duration) -> Vec<(Service, Secret)> {
    let end = Instant::now() + limit;
    // Lost once a call hangs, since the next one would hang as well.
    let mut store = Some(store);
    let token = |service| {
        let asked = store.take()?;
        let left = end.saturating_duration_since(Instant::now());
        let answer = within(left, move || (asked.get(service), asked)).ok()?;
        store = Some(answer.1);
        Some((service, answer.0.ok()??))
    };
    SERVICES.into_iter().filter_map(token).collect()
}

/// Nobody sees the standard error of the engine. The message of a panic is
/// left out, since it can hold any data.
fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let Some(place) = panic.location() {
            tracing::error!("something went wrong at {place}");
        }
        before(panic);
    }));
}

fn delete_database(database: &Path) -> Result<(), EngineError> {
    for side in ["", "-wal", "-shm"] {
        let mut file = database.as_os_str().to_owned();
        file.push(side);
        remove_if_there(Path::new(&file)).map_err(file_error(database))?;
    }
    Ok(())
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Waits for a signal that asks the engine to end, and returns its name. From
/// now on, closing the terminal does not end the process.
fn end_signal() -> io::Result<impl Future<Output = &'static str>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        loop {
            tokio::select! {
                _ = terminate.recv() => return "SIGTERM",
                _ = interrupt.recv() => return "SIGINT",
                _ = hangup.recv() => tracing::info!("the terminal was closed; going on"),
            }
        }
    })
}

#[cfg(test)]
mod tests;
