//! Sends a deed, and finds out what became of it.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::{Instant, sleep_until, timeout};

use super::Order;
use super::queue::run_item;
use super::words::{End, label, result};
use crate::domain::{Deed, Made};
use crate::engine::Engine;
use crate::engine::pace::By;
use crate::engine::sync::{Feed, fetch};
use crate::ports::{DEED_LIMIT, Found, GitHubItem, LOOK_LIMIT, PortError, Sent};
use crate::store::{DeedState, SavedDeed};

/// When to look for a deed after its answer got lost.
const LOOKS: &[Duration] = &[
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];
/// GitHub does a merge on its own, and can take minutes for it.
const LOOKS_FOR_MERGE: &[Duration] = &[
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(90),
    Duration::from_secs(120),
];
/// With each fetch, so many of the deeds that GitHub has only taken so far.
const MOST_AT_ONCE: usize = 5;
const NOT_ARRIVED: &str = "GitHub didn't get this.";
const NOT_DONE: &str = "GitHub took this, but didn't do it.";

fn looks(deed: &Deed) -> &'static [Duration] {
    match deed {
        Deed::Merge { .. } => LOOKS_FOR_MERGE,
        _ => LOOKS,
    }
}

/// How long after it was sent GitHub surely shows a deed.
pub fn last_look(deed: &Deed) -> Duration {
    looks(deed).last().copied().unwrap_or_default()
}

impl Engine {
    /// The only place that lets GitHub change anything.
    /// `is_again` is whether an older try may have worked too.
    pub(super) async fn make(&self, order: &Order, sent: Sent, is_again: bool) -> End {
        let login = *self.github_logins().borrow();
        let (hands, wanted) = (self.ports().hands.clone(), order.clone());
        let making = async move {
            let me = wanted.me.unwrap_or_default();
            hands.make(&me, &wanted.errand.deed).await
        };
        match fetch(DEED_LIMIT, "GitHub", making).await {
            Ok(Made::Pending(id)) => self.find_out(order, Sent { id, ..sent }, true).await,
            Ok(made) => End::Made(made),
            // Only these leave open what happened.
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                match self.find_out(order, sent, false).await {
                    End::Made(made) if is_again => End::OneOf(made),
                    end => end,
                }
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
    async fn find_out(&self, order: &Order, mut sent: Sent, is_taken: bool) -> End {
        let start = Instant::now();
        let deed = &order.errand.deed;
        let mut end = End::Unclear;
        for after in looks(deed) {
            sleep_until(start + *after).await;
            let is_shown = *after == last_look(deed);
            let me = order.me.as_deref();
            end = self.look_once(me, deed, &sent, is_shown, is_taken).await;
            match &end {
                End::Made(Made::Pending(id)) => sent.id = id.clone().or(sent.id),
                End::Made(_) | End::OneOf(_) | End::Absent(_) => return end,
                End::Not(_) | End::Unclear => {}
            }
        }
        match end {
            End::Made(_) => End::Made(Made::Pending(sent.id)),
            _ if is_taken => End::Made(Made::Pending(sent.id)),
            _ => End::Unclear,
        }
    }

    /// Looks once. Without a reason from GitHub, nothing found only proves something
    /// if `is_shown` says that GitHub would show the deed by now.
    async fn look_once(
        &self,
        me: Option<&str>,
        deed: &Deed,
        sent: &Sent,
        is_shown: bool,
        is_taken: bool,
    ) -> End {
        let hands = self.ports().hands.clone();
        let (me, asked, told) = (
            me.unwrap_or_default().to_string(),
            deed.clone(),
            sent.clone(),
        );
        let looking = async move { hands.find_out(&me, &asked, &told).await };
        // Without the time of GitHub, the deed may be one of those from before.
        let is_certain = sent.since.is_some() || !deed.is_sought_by_time();
        match fetch(LOOK_LIMIT, "GitHub", looking).await {
            Ok(Found::Made(made)) if is_certain => End::Made(made),
            Ok(Found::NotMade(Some(why))) if is_certain => End::Absent(why),
            Ok(Found::NotMade(None)) if is_certain && is_shown => {
                let why = if is_taken { NOT_DONE } else { NOT_ARRIVED };
                End::Absent(why.into())
            }
            Ok(_) | Err(_) => End::Unclear,
        }
    }

    /// Looks for a deed from before, perhaps from another run of the engine. `deed`
    /// has its texts, if they are still known. Returns how it ended, and `None` if
    /// that is still open or somebody else has settled it meanwhile.
    pub(super) async fn look_for_known(&self, saved: &SavedDeed, deed: &Deed) -> Option<End> {
        let is_shown = saved.is_shown_by(Timestamp::now());
        let is_taken = saved.state == DeedState::Taken;
        let me = saved.me.as_deref();
        let sent = saved.sent();
        let end = self.look_once(me, deed, &sent, is_shown, is_taken).await;
        let is_settled = {
            let mut state = self.lock();
            if state.stop.is_on {
                return None;
            }
            let is_settled = state.found(saved, &end);
            if is_settled {
                let label = label(deed);
                state.log_action(&label, &result(&end, &label));
                self.read_soon(&mut state, deed, None, Some(&end));
            }
            self.publish_news(&mut state);
            is_settled
        };
        if is_settled && matches!(end, End::Made(_)) {
            self.drop_text_of(&saved.id).await;
        }
        (is_settled || matches!(end, End::Made(Made::Pending(_)))).then_some(end)
    }

    /// Whether GitHub has done by now what it had only taken so far.
    pub async fn look_for_taken(&self) {
        let taken = {
            let state = self.lock();
            state.known.taken_from(state.github.me_now.as_deref())
        };
        for saved in taken.into_iter().take(MOST_AT_ONCE) {
            self.look_for_known(&saved, &saved.deed).await;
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
    match (deed, end.made()?) {
        (_, Made::Opened(pr)) => Some(GitHubItem::Pr(pr.clone())),
        (Deed::Start { repo, .. }, Made::Started(Some(run))) => Some(run_item(repo, *run)),
        _ => None,
    }
}
