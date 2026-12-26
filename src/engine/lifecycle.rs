//! The start and the end of the engine process.

use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::process::Signal;
use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};

use super::lock::{Lock, LockError};
use super::log::{self, Hidden};
use super::server::Server;
use super::socket::Socket;
use super::{Desk, Engine};
use crate::ai::{Environment, Host, Limits, Programs};
use crate::cli::Service;
use crate::demo;
use crate::engine::hosting::Host as WorkHost;
use crate::paths::{Paths, Profile, SocketTooLong};
use crate::ports::Ports;
use crate::pty::clear_leftovers;
use crate::secrets::{encoded_forms, from_env};
use crate::store::{Store, StoreError};
use crate::story_draft::DraftStore;

/// How long one call may take that blocks its thread, such as one to the
/// database, the keyring or to Git.
pub(crate) const BLOCKING_LIMIT: Duration = Duration::from_secs(10);

/// What the user agreed to send to an AI program, in the folder for data.
const CONSENTS: &str = "ai-consents.json";
/// Suggestions of an AI that the user doesn't want.
pub(super) const REJECTED: &str = "ai-rejected.json";
/// Where AI programs run.
const AI_FOLDER: &str = "ai";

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
/// runtime, so it must not be called from another one. The ports hand over all
/// secrets that they find to keep them out of the log.
pub fn run_engine(
    paths: &Paths,
    ports: impl FnOnce(&Hidden) -> Ports,
    demo: bool,
) -> Result<(), EngineError> {
    // A demo deletes its database, so it must never get the paths of real data.
    if demo != (paths.profile == Profile::demo()) {
        return Err(EngineError::NotTheDemo);
    }
    paths.check_socket()?;
    paths.create_dirs().map_err(EngineError::Folders)?;
    let lock = Lock::take(&paths.lock)?.ok_or(EngineError::AlreadyRunning)?;
    let hidden = Hidden::default();
    hide_environment(&hidden);
    log::start(&paths.log_dir, hidden.clone()).map_err(file_error(&paths.log_dir))?;
    log_panics();
    tracing::info!("engine {} started", env!("CARGO_PKG_VERSION"));
    clear_leftovers();
    let ports = ports(&hidden);
    let result = run_holding(lock, BLOCKING_LIMIT, async |lock| {
        serve(paths, lock, (ports, hidden), demo).await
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

async fn serve(
    paths: &Paths,
    lock: &Lock,
    (ports, hidden): (Ports, Hidden),
    demo: bool,
) -> Result<(), EngineError> {
    let end_signal = end_signal().map_err(EngineError::Runtime)?;
    if demo {
        delete_database(&paths.database)?;
    }
    let store = Store::open(&paths.database)?;
    let engine = Engine::new(ports, store, demo);
    let drafts = DraftStore::new(paths);
    if demo {
        drafts.clear().map_err(file_error(&paths.data_dir))?;
    }
    let settings = (!demo).then(|| paths.config_file.clone());
    let consents = paths.data_dir.join(CONSENTS);
    if demo {
        remove_if_there(&consents).map_err(file_error(&consents))?;
        let rejected = paths.data_dir.join(REJECTED);
        remove_if_there(&rejected).map_err(file_error(&rejected))?;
    }
    let desk = Desk::new(drafts, settings).with_ai(programs(paths, demo), consents);
    engine.keep_drafts(desk).await;
    let server = Server::new(engine.clone());
    let mut socket = Socket::open(paths, lock).map_err(file_error(&paths.runtime_dir))?;
    if !demo {
        engine.set_host(WorkHost::of_computer(&engine, paths, hidden));
        let engine = engine.clone();
        // It ends with the works when the server closes.
        tokio::spawn(async move { engine.run_works().await });
    }
    if demo && let Some(folder) = paths.database.parent() {
        engine.start_demo(folder).await;
    }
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

/// The demo starts no program.
fn programs(paths: &Paths, demo: bool) -> Arc<dyn Programs> {
    if demo {
        return demo::programs();
    }
    Arc::new(Host {
        environment: Environment::of_this_process(),
        folder: paths.data_dir.join(AI_FOLDER),
        limits: Limits::default(),
    })
}

/// The tokens in the environment, which are known before anyone uses them.
fn hide_environment(hidden: &Hidden) {
    let env = |name: &str| std::env::var(name).ok();
    for service in [Service::Jira, Service::Github] {
        let token = from_env(service, &env);
        hidden.add(token.iter().flat_map(encoded_forms).collect());
    }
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
///
/// A program inherits which signals are ignored, but none that is handled. So
/// all that a terminal sends are handled before the first session starts, or
/// Ctrl+\ and Ctrl+Z could do nothing in it.
fn end_signal() -> io::Result<impl Future<Output = &'static str>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut quit = signal(SignalKind::quit())?;
    let mut hangup = signal(SignalKind::hangup())?;
    for other in [Signal::TSTP, Signal::TTIN, Signal::TTOU] {
        // It stays handled when this goes.
        drop(signal(SignalKind::from_raw(other.as_raw()))?);
    }
    Ok(async move {
        loop {
            tokio::select! {
                _ = terminate.recv() => return "SIGTERM",
                _ = interrupt.recv() => return "SIGINT",
                _ = quit.recv() => return "SIGQUIT",
                _ = hangup.recv() => tracing::info!("the terminal was closed; going on"),
            }
        }
    })
}

#[cfg(test)]
mod tests;
