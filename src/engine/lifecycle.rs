//! The start and the end of the engine process.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};

use super::lock::{Lock, LockError};
use super::server::Server;
use super::socket::Socket;
use super::{Engine, log};
use crate::cli::Service;
use crate::paths::{Paths, Profile, SocketTooLong};
use crate::ports::Ports;
use crate::secrets::{Secret, from_env};
use crate::store::{Store, StoreError};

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
    log::start(&paths.log_dir, tokens()).map_err(file_error(&paths.log_dir))?;
    log_panics();
    tracing::info!("engine {} started", env!("CARGO_PKG_VERSION"));
    let result = run_holding(lock, async |lock| serve(paths, lock, ports, demo).await);
    match &result {
        Ok(()) => tracing::info!("engine stopped"),
        Err(error) => tracing::error!("{error}"),
    }
    result
}

/// Lets go of the lock last. Tasks that did not end in time can still have the
/// database open, and only the end of the runtime ends them all.
fn run_holding(
    lock: Lock,
    work: impl AsyncFnOnce(&Lock) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let runtime = Builder::new_current_thread().enable_all().build();
    let runtime = runtime.map_err(EngineError::Runtime)?;
    let result = runtime.block_on(work(&lock));
    // This waits for running `spawn_blocking` calls, however long they take. So
    // ports must give those a time limit, or the engine never ends.
    drop(runtime);
    drop(lock);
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

/// The tokens this process knows, to keep them out of the log.
fn tokens() -> Vec<Secret> {
    let env = |name: &str| std::env::var(name).ok();
    [Service::Jira, Service::Github]
        .into_iter()
        .filter_map(|service| from_env(service, &env))
        .collect()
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
mod tests {
    use std::sync::mpsc;

    use tempfile::TempDir;

    use super::*;
    use crate::engine::lock::{holder, wait_until_free};

    /// Notes whether the lock was still held when it went away.
    struct Witness {
        lock: PathBuf,
        held: mpsc::Sender<bool>,
    }

    impl Drop for Witness {
        fn drop(&mut self) {
            let holder = holder(&self.lock).expect("should look");
            self.held.send(holder.is_some()).expect("send");
        }
    }

    #[test]
    fn the_lock_outlives_tasks_that_did_not_end() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("engine.lock");
        let lock = Lock::take(&path).expect("should try").expect("free");
        let (held, was_held) = mpsc::channel();
        let witness = Witness {
            lock: path.clone(),
            held,
        };

        let stuck = async |_: &Lock| {
            tokio::spawn(async move {
                let _witness = witness;
                std::future::pending::<()>().await;
            });
            tokio::task::yield_now().await;
            Ok(())
        };
        run_holding(lock, stuck).expect("should end");

        assert_eq!(was_held.recv(), Ok(true));
        wait_until_free(&path);
    }

    #[test]
    fn deleting_a_missing_database_is_fine() {
        let folder = TempDir::new().expect("temp dir");
        let database = folder.path().join("cruisectl.db");
        delete_database(&database).expect("nothing to delete");
        fs::write(&database, "old").expect("write");
        fs::write(folder.path().join("cruisectl.db-wal"), "old").expect("write");

        delete_database(&database).expect("should delete");

        assert_eq!(fs::read_dir(folder.path()).expect("list").count(), 0);
    }
}
