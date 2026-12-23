//! The thread of all terminals, with a runtime of its own. So neither a flood of
//! output nor a slow emulator ever holds up the engine.

use std::io;
use std::thread;
use std::time::Duration;

use tokio::runtime::{Builder, Handle};
use tokio::sync::oneshot;

/// How long a look at a folder may still take at the end.
const LAST_LOOK: Duration = Duration::from_millis(100);

/// Ends with the value, and with it everything that runs on it.
pub struct TerminalThread {
    handle: Handle,
    _end: oneshot::Sender<()>,
}

impl TerminalThread {
    pub fn start() -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        let (end, ended) = oneshot::channel::<()>();
        let work = move || {
            // Nothing is ever sent: it ends when the sender is gone.
            let _ = runtime.block_on(ended);
            runtime.shutdown_timeout(LAST_LOOK);
        };
        thread::Builder::new()
            .name("terminals".into())
            .spawn(work)?;
        Ok(Self { handle, _end: end })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}
