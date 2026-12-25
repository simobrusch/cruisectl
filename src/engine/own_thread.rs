//! A thread with a runtime of its own, for work that would hold up the engine. That has
//! only one thread, which also answers the windows.

use std::io;
use std::thread;
use std::time::Duration;

use tokio::runtime::{Builder, Handle};
use tokio::sync::oneshot;

/// How long a look at a folder may still take at the end.
const LAST_LOOK: Duration = Duration::from_millis(100);

/// Ends with the value, and with it everything that runs on it.
pub struct OwnThread {
    handle: Handle,
    _end: oneshot::Sender<()>,
}

impl OwnThread {
    pub fn start(name: &str) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        let (end, ended) = oneshot::channel::<()>();
        let work = move || {
            // Nothing is ever sent: it ends when the sender is gone.
            let _ = runtime.block_on(ended);
            runtime.shutdown_timeout(LAST_LOOK);
        };
        thread::Builder::new().name(name.into()).spawn(work)?;
        Ok(Self { handle, _end: end })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}
