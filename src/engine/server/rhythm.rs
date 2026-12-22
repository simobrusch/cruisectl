//! When to sync, and when a demo has been left.

use std::time::Duration;

use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::task::AbortOnDropHandle;

use super::Server;

const WATCHED: Duration = Duration::from_secs(20);
const UNWATCHED: Duration = Duration::from_secs(2 * 60);
const DEMO_LIFE: Duration = Duration::from_secs(10 * 60);

impl Server {
    /// Syncs again and again: often while someone looks, and at once when a
    /// client asks.
    pub(super) async fn keep_synced(&self) {
        let mut clients = self.clients.subscribe();
        loop {
            self.sync_once().await;
            let synced = Instant::now();
            loop {
                let watched = *clients.borrow_and_update() > 0;
                let pause = if watched { WATCHED } else { UNWATCHED };
                tokio::select! {
                    () = sleep_until(synced + pause) => break,
                    () = self.sync_now.notified() => break,
                    // The pause may have become shorter or longer. The sender
                    // is part of the server, so this cannot fail.
                    _ = clients.changed() => {}
                }
            }
        }
    }

    /// Runs as a task of its own, so that a panic does not end the syncing.
    async fn sync_once(&self) {
        let engine = self.engine.clone();
        let round = tokio::spawn(async move { engine.sync().await });
        if AbortOnDropHandle::new(round).await.is_err() {
            tracing::error!("a sync failed unexpectedly; trying again later");
        }
    }

    /// Returns once no client has been there for a while.
    pub(super) async fn abandoned(&self) {
        let mut clients = self.clients.subscribe();
        loop {
            let empty = *clients.borrow_and_update() == 0;
            tokio::select! {
                () = sleep(DEMO_LIFE), if empty => return,
                _ = clients.changed() => {}
            }
        }
    }
}
