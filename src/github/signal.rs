//! What GitHub says without being asked for it, such as notifications.
//!
//! They depend on what the user watches there. So they only make the next look
//! come sooner, and are never the only way to learn about something.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;
use tokio::time::Instant;

use super::budget::{Api, Pace};
use super::reader::Reader;

/// GitHub doesn't want to be asked for them more often.
const PAUSE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default)]
pub(super) struct Signal {
    asked: Option<Instant>,
    /// The newest one that is known, once GitHub has answered. Older ones are no news.
    newest: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize)]
struct Notification {
    updated_at: Timestamp,
    repository: Repository,
    subject: Subject,
}

#[derive(Clone, Debug, Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Subject {
    #[serde(rename = "type")]
    kind: String,
}

impl Signal {
    /// The repos with news about pull requests, in small letters. Without an answer
    /// there are none, which only means that everything comes at its usual time.
    pub async fn look(&mut self, on: &Reader) -> HashSet<String> {
        let pause = match on.pace(Api::Rest) {
            Pace::Normal => PAUSE,
            Pace::Slow => PAUSE * 2,
            Pace::OnlyUser => return HashSet::new(),
        };
        if self.asked.is_some_and(|asked| asked.elapsed() < pause) {
            return HashSet::new();
        }
        let query = [("per_page", "50")];
        let heard = on.get::<Vec<Notification>>(&["notifications"], &query);
        let heard = heard.await;
        self.asked = Some(Instant::now());
        let news = match heard {
            Ok(news) => news.into_inner(),
            Err(error) => {
                tracing::debug!("no notifications from GitHub: {error}");
                return HashSet::new();
            }
        };
        let (news, _) = news.as_ref().clone().split();
        let known = self.newest;
        let newest = news.iter().map(|x| x.updated_at).max().max(known);
        // After an empty inbox, whatever comes is new.
        self.newest = Some(newest.unwrap_or(Timestamp::MIN));
        // At the start, everything is read anyway.
        let is_new = |x: &&Notification| known.is_some_and(|known| x.updated_at > known);
        let is_ours = |x: &&Notification| matches!(&*x.subject.kind, "PullRequest" | "CheckSuite");
        let news = news.iter().filter(is_new).filter(is_ours);
        news.map(|x| x.repository.full_name.to_lowercase())
            .collect()
    }
}
