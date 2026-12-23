//! When to sync, and when a demo has been left.

use std::pin::pin;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};
use tokio_util::task::AbortOnDropHandle;

use super::Server;
use crate::engine::pace::By;
use crate::engine::sync::Feed;

const WATCHED: Duration = Duration::from_secs(20);
const UNWATCHED: Duration = Duration::from_secs(2 * 60);
const DEMO_LIFE: Duration = Duration::from_secs(10 * 60);

/// When someone last asked for a sync of each source. One for all would also try
/// the rejected login of another service again.
#[derive(Default)]
pub(super) struct Asked {
    jira: watch::Sender<Option<Instant>>,
    github: watch::Sender<Option<Instant>>,
    agents: watch::Sender<Option<Instant>>,
}

impl Asked {
    fn of(&self, feed: Feed) -> &watch::Sender<Option<Instant>> {
        match feed {
            Feed::Jira => &self.jira,
            Feed::GitHub => &self.github,
            Feed::Agents => &self.agents,
        }
    }

    fn now(&self, feed: Feed) {
        self.of(feed).send_replace(Some(Instant::now()));
    }

    pub(super) fn for_all(&self) {
        for feed in [Feed::Jira, Feed::GitHub, Feed::Agents] {
            self.now(feed);
        }
    }
}

impl Server {
    /// Syncs again and again: often while someone looks, and soon when a client
    /// asks. Each source has its own rhythm, so that none waits for another.
    pub(super) async fn keep_synced(&self) {
        tokio::join!(
            self.keep_feed_synced(Feed::Jira),
            self.keep_feed_synced(Feed::GitHub),
            self.keep_feed_synced(Feed::Agents),
        );
    }

    async fn keep_feed_synced(&self, feed: Feed) {
        let mut asked = self.asked.of(feed).subscribe();
        loop {
            self.engine.wait_for(feed).await;
            // Whoever asked during the wait gets this sync.
            let by = self.owed(feed, &mut asked).map_or(By::Engine, By::User);
            self.sync_once(feed, by).await;
            self.until_next(feed, &mut asked).await;
        }
    }

    /// Call this when the user has a new login and the client of the service
    /// already uses it: it is tried at once, whatever became of the old one.
    pub(super) fn logged_in(&self, feed: Feed) {
        self.engine.forget_rejection(feed);
        self.asked.now(feed);
    }

    /// When a client asked for a sync that it has not got yet.
    fn owed(&self, feed: Feed, asked: &mut watch::Receiver<Option<Instant>>) -> Option<Instant> {
        let last = *asked.borrow_and_update();
        last.filter(|asked| self.engine.owes(feed, *asked))
    }

    /// Returns when it is time for the next sync.
    async fn until_next(&self, feed: Feed, asked: &mut watch::Receiver<Option<Instant>>) {
        let mut clients = self.clients.subscribe();
        let synced = Instant::now();
        let mut pauses = pin!(self.engine.end_pauses(feed));
        while self.owed(feed, asked).is_none() {
            let watched = *clients.borrow_and_update() > 0;
            let pause = if watched { WATCHED } else { UNWATCHED };
            tokio::select! {
                () = sleep_until(synced + pause) => return,
                // Goes on to the next sync as planned: a service that was busy
                // gets no extra one.
                () = &mut pauses => {}
                // The senders are part of the server, so these cannot fail.
                _ = asked.changed() => {}
                // The pause may have become shorter or longer.
                _ = clients.changed() => {}
            }
        }
    }

    /// Runs as a task of its own, so that a panic does not end the syncing.
    async fn sync_once(&self, feed: Feed, by: By) {
        let engine = self.engine.clone();
        let round = tokio::spawn(async move { engine.sync_feed(feed, by).await });
        if AbortOnDropHandle::new(round).await.is_err() {
            tracing::error!("a sync failed unexpectedly; trying again later");
        }
    }

    /// Returns once no client has been there and no shell has run for a while.
    pub(super) async fn abandoned(&self) {
        let mut clients = self.clients.subscribe();
        let mut updates = self.engine.subscribe();
        let mut end = None;
        loop {
            let has_shell = !updates.borrow_and_update().running_shells().is_empty();
            if *clients.borrow_and_update() > 0 || has_shell {
                end = None;
            } else {
                end.get_or_insert_with(|| Instant::now() + DEMO_LIFE);
            }
            tokio::select! {
                () = sleep_until(end.unwrap_or_else(Instant::now)), if end.is_some() => return,
                _ = clients.changed() => {}
                _ = updates.changed() => {}
            }
        }
    }
}
