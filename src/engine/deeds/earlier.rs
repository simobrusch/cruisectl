//! What is found out before a deed goes out: what became of an earlier try, and what
//! time it is for GitHub.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::timeout;

use super::words::{End, label, not_sent};
use super::{Order, is_over, outcome_of};
use crate::domain::DeedId;
use crate::engine::Engine;
use crate::protocol::ActionOutcome;
use crate::store::SavedDeed;

/// How long a deed waits for the time of GitHub. It goes out without that too.
const TIME_LIMIT: Duration = Duration::from_secs(10);

impl Engine {
    /// Asks GitHub before the user. If that settles it, nobody has to decide.
    pub(super) async fn ask_github_first(&self, saved: &SavedDeed, order: &Order) -> ActionOutcome {
        let deed = &order.errand.deed;
        let end = self.look_for_known(saved, deed).await;
        // An older one says nothing about what the user wants now.
        if let Some(End::Made(made)) = &end
            && (saved.is_same_try(Timestamp::now()) || !is_over(made))
        {
            let next = order
                .next()
                .map(|next| not_sent(&label(&next.errand.deed), ""));
            let since = self.lock().known.since(&saved.id);
            return outcome_of(deed, made, next.as_deref(), since);
        }
        let quick = self.quick_environments(deed).await;
        let mut state = self.lock();
        match self.question_now(&mut state, order, &quick) {
            Ok(question) => state.ask_about(order, question),
            Err(outcome) => outcome,
        }
    }

    /// The user has looked for it on GitHub, and says what they saw.
    pub async fn settle(&self, id: &DeedId, at: Timestamp, is_there: bool) {
        self.change(|state| state.settle_deed(id, at, is_there));
        if self.lock().is_made(id) {
            self.drop_text_of(id).await;
        }
    }

    /// Right before a deed goes out.
    pub(super) async fn time_of_github(&self) -> Option<Timestamp> {
        let hands = self.ports().hands.clone();
        let asked = timeout(TIME_LIMIT, async move { hands.now().await });
        asked.await.ok().flatten()
    }
}
