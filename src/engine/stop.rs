//! The end of the engine: running actions end now, and nothing new starts.

use std::collections::HashMap;

use tokio::sync::watch;

use super::core::Engine;
use super::sync::Round;
use super::text;
use crate::protocol::ActionOutcome;

/// Part of the state, so that every look at it is under the same lock.
#[derive(Default)]
pub struct Stop {
    pub is_on: bool,
    /// How the actions ended that ran at the stop.
    outcomes: HashMap<u64, ActionOutcome>,
}

impl Stop {
    pub fn outcome(&self, id: u64) -> ActionOutcome {
        let known = self.outcomes.get(&id).cloned();
        known.unwrap_or_else(|| ActionOutcome::Failed(text::STOPPING.into()))
    }
}

impl Engine {
    /// Ends every running action as far as it got, with its log entry, and stops
    /// the engine for good: it sends nothing more to a service, fetches nothing, and
    /// refuses new actions. Answers that still arrive are ignored.
    pub fn give_up_running(&self) {
        let mut state = self.lock();
        state.drop_waiting();
        state.new_stories.end_ai();
        let running: Vec<u64> = state.changes.iter().map(|change| change.id).collect();
        for id in &running {
            let outcome = state.finish(*id, Round::default());
            state.stop.outcomes.insert(*id, outcome);
        }
        let deeds = state.end_deeds();
        let has_ended = !(running.is_empty() && deeds.is_empty());
        state.stop.outcomes.extend(deeds);
        if state.synced_at().is_some() {
            state.save_age();
        }
        state.stop.is_on = true;
        self.save(&state.store);
        if has_ended {
            self.publish(&mut state);
        }
        drop(state);
        self.stopped().send_replace(true);
    }

    /// Drops the changes that were not sent yet. Those on their way go on.
    pub fn give_up_waiting(&self) {
        self.change(|state| {
            state.drop_waiting();
            state.drop_waiting_deeds();
            state.new_stories.end_ai();
        });
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.lock().stop.is_on
    }

    /// Returns once the engine was stopped.
    pub(super) async fn wait_for_stop(&self) {
        let mut stopped: watch::Receiver<bool> = self.stopped().subscribe();
        // An error would mean that the engine is gone, but `self` holds it.
        let _ = stopped.wait_for(|on| *on).await;
    }
}
