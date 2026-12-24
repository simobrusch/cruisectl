//! The way of a deed: from what the user decided to one change on GitHub.
//!
//! It is on disk that a deed is sent before GitHub gets it, and it's sent once. If
//! the answer gets lost, we only look for what became of it. If nobody can find
//! out, the user decides whether it goes out again.

mod after;
mod objections;
mod queue;
mod words;

use jiff::Timestamp;
use tokio::time::timeout;
use uuid::Uuid;

use self::objections::objection;
pub use self::queue::Deeds;
use self::queue::item;
pub use self::words::is_on_github;
use self::words::{End, ask_again, is_unclear, label, message, result, unchanged};
use super::Engine;
use super::action_log::NOTE_LIMIT;
use super::disk::Disk;
use super::failure::Failure;
use super::linking::link;
use super::state::State;
use super::sync::Feed;
use super::text::{Label, REPORT, STOPPING};
use super::trouble::Source;
use crate::domain::{Ask, Consent, Deed, question};
use crate::ports::PortError;
use crate::protocol::ActionOutcome;

const OTHER_LOGIN: &str = "Nothing was changed. You are logged in to GitHub as somebody else now. \
    Look at it again first.";
const UNKNOWN_LOGIN: &str = "Nothing was changed. cruisectl doesn't know yet who is logged in to \
    GitHub. Try again after the next sync.";
const OF_PERSON: &str = "Nothing was changed. A person wrote this, so answer it on GitHub.";
const NOT_SAVED: &str = "Your answer counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";
const NOT_LOGGED: &str = "The action log couldn't be saved, so this wasn't sent to GitHub.";

/// A deed, and whose it is.
#[derive(Clone)]
struct Order {
    /// Which question this answers.
    by: (Uuid, u64),
    /// The GitHub login that the user saw.
    me: Option<String>,
    deed: Deed,
}

impl Engine {
    /// Does it only for the GitHub login that the user saw, which is `me`, and only
    /// after the user has said yes to the question about it. A client answers that
    /// with the same `request` number and the same deed. Returns once the result
    /// can't get lost. The deed goes on even if the caller stops waiting.
    pub async fn do_deed(
        &self,
        client: Uuid,
        request: u64,
        me: Option<&str>,
        deed: Deed,
        consent: &Consent,
    ) -> ActionOutcome {
        if let Deed::Link { .. } | Deed::ForgetLink { .. } | Deed::Answer { .. } = deed {
            return match self.keep_here(me, deed) {
                Ok(disk) => until_saved(&disk).await,
                Err(why) => ActionOutcome::Failed(why),
            };
        }
        let order = Order {
            by: (client, request),
            me: me.map(Into::into),
            deed,
        };
        let number = match self.begin_deed(&order, consent) {
            Ok(number) => number,
            Err(outcome) => return outcome,
        };
        let engine = self.clone();
        let task = tokio::spawn(async move {
            tokio::select! {
                // First, because the stop has decided how it ended.
                biased;
                () = engine.wait_for_stop() => engine.lock().stop.outcome(number),
                outcome = engine.carry_out(number, &order) => outcome,
            }
        });
        // The ports can't panic in there, so this is a bug in the engine.
        task.await
            .unwrap_or_else(|_| ActionOutcome::Failed(REPORT.into()))
    }

    /// For what stays on this computer. Returns the disk that saves it now.
    fn keep_here(&self, me: Option<&str>, deed: Deed) -> Result<Disk, String> {
        let mut state = self.lock();
        state.may_act(me)?;
        let disk = match deed {
            Deed::Answer { pr, remark, answer } => {
                if state.github.is_of_person(&pr, &remark) {
                    return Err(OF_PERSON.into());
                }
                state.keep_answer(pr, remark, answer);
                state.store.clone()
            }
            deed => link(&mut state, &deed)?,
        };
        self.publish(&mut state);
        Ok(disk)
    }

    /// Gives the deed a number and a place in the queue, or asks the user first.
    fn begin_deed(&self, order: &Order, consent: &Consent) -> Result<u64, ActionOutcome> {
        let mut state = self.lock();
        let ask = self.question_now(&mut state, order);
        let ask = ask.map_err(ActionOutcome::Failed)?;
        let was_asked = state.deeds.was_asked(order.by, &order.deed, &ask);
        if !(was_asked && ask.is_met_by(consent)) {
            return Err(state.ask_about(order, ask));
        }
        let number = state.next_id();
        state.deeds.add(number, &order.deed, ask);
        self.publish(&mut state);
        Ok(number)
    }

    /// What the user has to agree to now, or why the deed can't go out.
    fn question_now(&self, state: &mut State, order: &Order) -> Result<Ask, String> {
        state.may_act(order.me.as_deref())?;
        if let Some(why) = self.sources().turns(Feed::GitHub).closed() {
            return Err(unchanged(&why.to_string()));
        }
        let deed = &order.deed;
        let snapshot = self.updates().borrow().clone();
        if let Some(why) = objection(deed, &snapshot) {
            // Perhaps we are the ones with the old data.
            self.read_soon(state, deed, None);
            return Err(unchanged(&why));
        }
        let ask = question(deed, &snapshot).ok_or_else(|| unchanged(REPORT))?;
        let label = label(deed);
        Ok(if state.is_unclear(&label) {
            ask_again(ask, &label)
        } else {
            ask
        })
    }

    async fn carry_out(&self, number: u64, order: &Order) -> ActionOutcome {
        if !self.has_its_turn(number).await {
            return ActionOutcome::Failed(unchanged(STOPPING));
        }
        let label = label(&order.deed);
        if let Err(outcome) = self.check_again(number, order, &label) {
            return outcome;
        }
        if let Err(why) = self.note(number).await {
            let why = match why {
                Failure::NotLogged(why) => format!("{NOT_LOGGED} {why}"),
                _ => NOT_LOGGED.into(),
            };
            let end = End::Not(PortError::NotSent(why));
            return self.finish_deed(number, order, &label, &end);
        }
        {
            let mut state = self.lock();
            if state.stop.is_on || state.deeds.is_next(number).is_none() {
                return ActionOutcome::Failed(unchanged(STOPPING));
            }
            state.deeds.send_off(number);
        }
        let end = self.make(order, Timestamp::now()).await;
        self.finish_deed(number, order, &label, &end)
    }

    /// Returns whether the deed may still go out once all before it at the same
    /// place are over.
    async fn has_its_turn(&self, number: u64) -> bool {
        let mut updates = self.subscribe();
        loop {
            match self.lock().deeds.is_next(number) {
                None => return false,
                Some(true) => return true,
                Some(false) => {}
            }
            if updates.changed().await.is_err() {
                return false;
            }
        }
    }

    /// While it waited, all can have changed that the user has agreed to. Then the
    /// deed ends here. Otherwise the log has it from now on.
    fn check_again(&self, number: u64, order: &Order, label: &Label) -> Result<(), ActionOutcome> {
        let mut state = self.lock();
        let is_known = |state: &State| state.deeds.is_next(number).is_some();
        if state.stop.is_on || !is_known(&state) {
            return Err(ActionOutcome::Failed(unchanged(STOPPING)));
        }
        let outcome = match self.question_now(&mut state, order) {
            Ok(ask) if state.deeds.is_agreed(number, &ask) => {
                state.log_start_at(number, label, None);
                self.publish(&mut state);
                return Ok(());
            }
            Ok(ask) => state.ask_about(order, ask),
            Err(why) => ActionOutcome::Failed(why),
        };
        state.deeds.remove(number);
        self.publish(&mut state);
        Err(outcome)
    }

    fn finish_deed(&self, number: u64, order: &Order, label: &Label, end: &End) -> ActionOutcome {
        let mut state = self.lock();
        if state.stop.is_on {
            return state.stop.outcome(number);
        }
        state.log_end(number, label, &result(end, label));
        state.deeds.is_over(number);
        let outcome = match end {
            End::Made(made) => ActionOutcome::Done(message(made, label)),
            End::Not(why) => ActionOutcome::Failed(unchanged(&why.to_string())),
            End::Unclear => match self.question_now(&mut state, order) {
                Ok(ask) => state.ask_about(order, ask),
                Err(_) => ActionOutcome::Failed(result(end, label)),
            },
        };
        self.read_soon(&mut state, &order.deed, Some((number, end)));
        self.publish(&mut state);
        outcome
    }

    /// Asks GitHub for what the deed is about. Until that is known, no other deed at
    /// the same place goes out.
    fn read_soon(&self, state: &mut State, deed: &Deed, over: Option<(u64, &End)>) {
        let new = over.and_then(|(_, end)| after::item_of(deed, end));
        for item in item(deed).into_iter().chain(new) {
            state.github.read_again(item);
        }
        let (engine, number) = (self.clone(), over.map(|(number, _)| number));
        tokio::spawn(async move { engine.read_after(number).await });
    }
}

impl State {
    /// Whether the user still has the login that they saw.
    fn may_act(&self, me: Option<&str>) -> Result<(), String> {
        let why = match (self.github.me_now.as_deref(), me) {
            _ if self.stop.is_on => STOPPING,
            (None, _) => UNKNOWN_LOGIN,
            (now, me) if now != me => OTHER_LOGIN,
            _ => return Ok(()),
        };
        Err(why.into())
    }

    /// Whether nobody knows what became of the last deed like this.
    fn is_unclear(&self, label: &Label) -> bool {
        let mut lines = self.log.lines().iter();
        let last = lines.find(|line| line.what == label.what && line.target == label.target);
        last.is_some_and(is_unclear)
    }

    fn ask_about(&mut self, order: &Order, ask: Ask) -> ActionOutcome {
        self.deeds.asks(order.by, order.deed.clone(), ask.clone());
        match ask {
            Ask::Yes(question) => ActionOutcome::NeedsConfirmation(question),
            Ask::Word { question, word } => ActionOutcome::NeedsTyped { question, word },
        }
    }
}

async fn until_saved(disk: &Disk) -> ActionOutcome {
    // What the disk still lacks then says enough.
    let _ = timeout(NOTE_LIMIT, disk.until_idle()).await;
    if disk.lacks(Source::SavedAnswers) {
        ActionOutcome::Failed(NOT_SAVED.into())
    } else {
        ActionOutcome::Done(String::new())
    }
}
