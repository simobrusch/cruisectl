//! Forgets works that have been over for a while, or the list of them would only grow.
//!
//! This is about what cruisectl knows of them. It touches no folder, no branch and no pull
//! request.

use std::sync::Arc;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use tokio::time::{MissedTickBehavior, interval};

use super::shelf::{Hub, WorkState};

const KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);
const PAUSE: Duration = Duration::from_secs(60 * 60);

pub(super) async fn forget_old(hub: Arc<Hub>) {
    let mut hours = interval(PAUSE);
    hours.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = hub.closing.cancelled() => return,
            _ = hours.tick() => {}
        }
        let now = hub.outside.clock.now();
        let states = hub.states().into_iter();
        for state in states.filter(|state| is_old(state, now)) {
            let id = state.saved.work.id;
            // If it can't be deleted, it has to stay in the list, or it would be back after
            // the next start.
            match hub.outside.book.forget(id).await {
                Ok(()) => hub.remove(id),
                Err(error) => tracing::warn!("an old work could not be deleted: {error}"),
            }
        }
    }
}

fn is_old(state: &WorkState, now: Timestamp) -> bool {
    let work = &state.saved.work;
    // While one is open, its program may still run in the folder.
    let has_step = work.step.is_some();
    // A time that can't be read counts as this one.
    let is_known = work.since != Timestamp::UNIX_EPOCH;
    let is_time = is_known && now.duration_since(work.since) >= KEPT;
    // Files or commits that were only in its folder at the end, for example, or a part of
    // the work that can't be read. Without the work, nobody would tell the user of them.
    let has_left = || work.left_over().is_some();
    work.phase.is_over() && !has_step && is_time && !has_left()
}
