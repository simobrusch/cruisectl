//! The second of two deeds that the user has agreed to together.

use jiff::Timestamp;

use super::objections::objection_to_next;
use super::queue::First;
use super::words::{End, label, not_sent, what_followed};
use super::{Order, is_sure};
use crate::engine::Engine;
use crate::engine::text::STOPPING;
use crate::protocol::ActionOutcome;

const UNSURE_BEFORE: &str = "Nobody knows yet whether an earlier try worked. Look at it on GitHub.";

impl Engine {
    /// The first of two is surely made. The second one keeps its place in the queue,
    /// unless something speaks against it now.
    pub(super) fn finish_first(
        &self,
        number: u64,
        order: &Order,
        end: &End,
        next: &Order,
        first: &First,
        since: Option<Timestamp>,
    ) -> Result<(), ActionOutcome> {
        let mut state = self.lock();
        if state.stop.is_on {
            return Err(state.stop.outcome(number));
        }
        Self::note_end(&mut state, number, order, end);
        let then = &next.errand.deed;
        let past = state.known.past(&next.id(), Timestamp::now());
        let snapshot = self.updates().borrow().clone();
        let why = match self.obstacle(&state, next) {
            Some(why) => Some(why),
            None if past.is_open() || state.deeds.has(&next.id()) => Some(UNSURE_BEFORE.into()),
            None => objection_to_next(then, &snapshot),
        };
        if let Some(why) = why {
            state.deeds.is_over(number);
            self.read_soon(&mut state, &order.errand.deed, Some(number), Some(end));
            self.publish(&mut state);
            return Err(first.and(&not_sent(&label(then), &why), false));
        }
        state.deeds.goes_on(number, next, first.clone());
        self.write_down(&mut state, number, next, since);
        Ok(())
    }

    pub(super) async fn go_on(&self, number: u64, next: &Order, first: &First) -> ActionOutcome {
        let deed = &next.errand.deed;
        let label = label(deed);
        let Some(end) = self.send_off(number, next).await else {
            return first.and(&not_sent(&label, STOPPING), false);
        };
        let mut state = self.lock();
        if state.stop.is_on {
            return state.stop.outcome(number);
        }
        Self::note_end(&mut state, number, next, &end);
        state.deeds.is_over(number);
        self.read_soon(&mut state, deed, Some(number), Some(&end));
        self.publish(&mut state);
        let is_whole = matches!(&end, End::Made(made) if is_sure(made));
        first.and(&what_followed(&end, &label), is_whole)
    }
}
