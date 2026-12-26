//! A thread with a runtime of its own, for work that would hold up the engine. That has
//! only one thread, which also answers the windows.

use std::io;
use std::thread;
use std::time::Duration;

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::oneshot;
use tokio::time::timeout;

/// How long a look at a folder may still take at the end.
const LAST_LOOK: Duration = Duration::from_millis(100);

/// Ends with the value, and with it everything that runs on it. Only `end` waits for
/// that.
pub struct OwnThread {
    handle: Handle,
    end: oneshot::Sender<()>,
    ended: oneshot::Receiver<()>,
}

impl OwnThread {
    pub fn start(name: &str) -> io::Result<Self> {
        Self::with(name, Builder::new_current_thread().enable_all().build()?)
    }

    pub fn with(name: &str, runtime: Runtime) -> io::Result<Self> {
        let handle = runtime.handle().clone();
        // Nothing is ever sent on these: each side only notices that the other is gone.
        let (end, wish) = oneshot::channel::<()>();
        let (running, ended) = oneshot::channel::<()>();
        let work = move || {
            let _running = running;
            let _ = runtime.block_on(wish);
            runtime.shutdown_timeout(LAST_LOOK);
        };
        thread::Builder::new().name(name.into()).spawn(work)?;
        Ok(Self { handle, end, ended })
    }

    /// Ends everything that runs on it and waits for that, but no longer than this. Says
    /// whether it has ended.
    pub async fn end(self, limit: Duration) -> bool {
        drop(self.end);
        timeout(limit, self.ended).await.is_ok()
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// Takes a while to go.
    struct Slow(Duration, Arc<AtomicBool>);

    impl Drop for Slow {
        fn drop(&mut self) {
            thread::sleep(self.0);
            self.1.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn the_end_waits_for_all_that_runs_there_but_not_for_ever() {
        for (time, limit) in [(200, 20_000), (20_000, 100)] {
            let [time, limit] = [time, limit].map(Duration::from_millis);
            let thread = OwnThread::start("test").expect("a thread");
            let is_gone = Arc::new(AtomicBool::default());
            let slow = Slow(time, Arc::clone(&is_gone));
            thread.handle().spawn(async move {
                let _slow = slow;
                std::future::pending::<()>().await;
            });
            // It has begun then.
            thread.handle().spawn(async {}).await.expect("should run");

            let has_ended = thread.end(limit).await;

            assert_eq!(has_ended, time < limit);
            assert_eq!(is_gone.load(Ordering::SeqCst), has_ended);
        }
    }
}
