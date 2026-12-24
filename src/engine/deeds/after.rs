//! Sends a deed, and finds out what became of it.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::{Instant, sleep_until, timeout};

use super::Order;
use super::queue::run_item;
use super::words::End;
use crate::domain::{Deed, Made};
use crate::engine::Engine;
use crate::engine::pace::By;
use crate::engine::sync::{Feed, fetch};
use crate::ports::{DEED_LIMIT, Found, GitHubItem, LOOK_LIMIT, PortError};

/// When to look for a deed after its answer got lost.
const LOOKS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];
const NOT_ARRIVED: &str = "GitHub didn't get this.";
const NOT_DONE: &str = "GitHub took this, but didn't do it.";

/// What the last look has found.
enum Seen {
    Nothing,
    /// GitHub has it, but it isn't done.
    Pending,
    NotMade,
}

impl Engine {
    /// The only place that lets GitHub change anything.
    pub(super) async fn make(&self, order: &Order, since: Timestamp) -> End {
        let login = *self.github_logins().borrow();
        let (hands, sent) = (self.ports().hands.clone(), order.clone());
        let making = async move {
            let me = sent.me.unwrap_or_default();
            hands.make(&me, &sent.deed).await
        };
        match fetch(DEED_LIMIT, "GitHub", making).await {
            Ok(Made::Pending) => self.find_out(order, since, true).await,
            Ok(made) => End::Made(made),
            // Only these leave open what happened.
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                self.find_out(order, since, false).await
            }
            Err(why) => {
                if why.closes_service() {
                    self.close_github(login, &why);
                }
                End::Not(why)
            }
        }
    }

    /// Looks a few times. That nothing is there counts only at the end: GitHub can
    /// take a while to show what it did. `is_taken` is whether it surely has the
    /// deed.
    async fn find_out(&self, order: &Order, since: Timestamp, is_taken: bool) -> End {
        let start = Instant::now();
        let mut seen = Seen::Nothing;
        for after in LOOKS {
            sleep_until(start + after).await;
            let (hands, sent) = (self.ports().hands.clone(), order.clone());
            let looking = async move {
                let me = sent.me.unwrap_or_default();
                hands.find_out(&me, &sent.deed, since).await
            };
            seen = match fetch(LOOK_LIMIT, "GitHub", looking).await {
                Ok(Found::Made(Made::Pending)) => Seen::Pending,
                Ok(Found::Made(made)) => return End::Made(made),
                Ok(Found::NotMade(Some(why))) => return End::Not(PortError::Refused(why)),
                Ok(Found::NotMade(None)) => Seen::NotMade,
                Ok(Found::Unclear) | Err(_) => Seen::Nothing,
            };
        }
        match seen {
            Seen::Pending => End::Made(Made::Pending),
            Seen::Nothing if is_taken => End::Made(Made::Pending),
            Seen::Nothing => End::Unclear,
            Seen::NotMade => {
                let why = if is_taken { NOT_DONE } else { NOT_ARRIVED };
                End::Not(PortError::Refused(why.into()))
            }
        }
    }

    /// Reads GitHub anew, and lets the next deed go after this one.
    pub(super) async fn read_after(&self, over: Option<u64>) {
        let engine = self.clone();
        let sync = async move { engine.sync_feed(Feed::GitHub, By::Engine).await };
        // A slow one goes on, but nobody waits for it.
        let _ = timeout(LOOK_LIMIT, tokio::spawn(sync)).await;
        if let Some(number) = over {
            self.change(|state| state.deeds.remove(number));
        }
    }
}

/// What a deed has made that wasn't there before.
pub(super) fn item_of(deed: &Deed, end: &End) -> Option<GitHubItem> {
    match (deed, end) {
        (_, End::Made(Made::Opened(pr))) => Some(GitHubItem::Pr(pr.clone())),
        (Deed::Start { repo, .. }, End::Made(Made::Started(Some(run)))) => {
            Some(run_item(repo, *run))
        }
        _ => None,
    }
}
