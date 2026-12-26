//! The way of a deed: from what the user decided to one change on GitHub.
//!
//! It is on disk that a deed is sent before GitHub gets it, and it's sent once. If
//! the answer gets lost, we only look for what became of it. If nobody can find
//! out, the user decides whether it goes out again. A deed is known by its whole
//! content, so nobody is asked about one as if it was new that may be there
//! already.

mod after;
mod earlier;
mod follow;
mod known;
mod local;
mod objections;
mod queue;
mod quick;
mod texts;
mod tries;
mod turns;
mod warning;
mod words;

use std::sync::Arc;

use jiff::Timestamp;
use tokio::time::timeout;
use uuid::Uuid;

use self::after::Trail;
pub use self::known::Known;
pub use self::local::Reviews;
use self::objections::{objection, objection_to_next};
pub use self::queue::Deeds;
use self::queue::{First, Question, item};
use self::quick::Quick;
pub use self::texts::Texts;
pub use self::turns::is_told;
use self::warning::with_past;
use self::words::{End, ON_ITS_WAY, label, message, not_sent, refused, result};
pub use self::words::{is_on_github, unchanged};
use super::Engine;
use super::action_log::NOTE_LIMIT;
use super::failure::Failure;
use super::state::State;
use super::sync::Feed;
use super::text::{REPORT, STOPPING};
use super::trouble::Source;
use crate::domain::{Ask, Consent, Deed, DeedId, Errand, Made, Snapshot, question_about};
use crate::ports::PortError;
use crate::protocol::ActionOutcome;
use crate::store::SavedDeed;

const OTHER_LOGIN: &str = "You are logged in to GitHub as somebody else now. Look at it again \
    first.";
const UNKNOWN_LOGIN: &str = "cruisectl doesn't know yet who is logged in to GitHub. Try again \
    after the next sync.";
const REVIEW_ON_ITS_WAY: &str = "Another review of this is on its way. Wait for its end.";
const NOT_LOGGED: &str = "The action log couldn't be saved, so this wasn't sent to GitHub.";
const NOT_KNOWN: &str = "This couldn't be saved on your computer, so it wasn't sent to GitHub. \
    Check the disk space, then try again.";

/// A deed, and whose it is.
#[derive(Clone)]
pub struct Order {
    /// Which question this answers.
    by: (Uuid, u64),
    /// The GitHub login that the user saw.
    me: Option<String>,
    errand: Errand,
}

impl Order {
    fn id(&self) -> DeedId {
        DeedId::of(self.me.as_deref(), &self.errand.deed)
    }

    /// What the user wants after this one.
    fn next(&self) -> Option<Self> {
        let then = self.errand.then.clone()?;
        Some(Self {
            errand: then.into(),
            ..self.clone()
        })
    }
}

/// What to do with a deed now.
enum Turn {
    /// It has this number and a place in the queue.
    Goes(u64),
    /// Nobody knows what became of the last one, but GitHub may tell.
    LooksFirst(Box<SavedDeed>),
}

impl Engine {
    /// Does it only for the GitHub login that the user saw, which is `me`, and only
    /// after the user has said yes to the question about it. A client answers that
    /// with the same `request` number and the same errand. Returns once the result
    /// can't get lost. The deed goes on even if the caller stops waiting.
    pub async fn do_deed(
        &self,
        client: Uuid,
        request: u64,
        me: Option<&str>,
        errand: Errand,
        consent: &Consent,
    ) -> ActionOutcome {
        if matches!(
            errand.deed,
            Deed::Link { .. }
                | Deed::ForgetLink { .. }
                | Deed::Answer { .. }
                | Deed::ForgetAnswer { .. }
        ) {
            let outcome = self.do_here(me, errand.deed).await;
            if let (ActionOutcome::Done(_), Some(text)) = (&outcome, &errand.text) {
                self.throw_away(text).await;
            }
            return outcome;
        }
        let order = Order {
            by: (client, request),
            me: me.map(Into::into),
            errand,
        };
        let quick = self.quick_environments(&order.errand.deed).await;
        let turn = match self.begin_deed(&order, consent, &quick) {
            Ok(turn) => turn,
            Err(outcome) => return outcome,
        };
        let engine = self.clone();
        let task = tokio::spawn(async move {
            let number = match turn {
                Turn::Goes(number) => Some(number),
                Turn::LooksFirst(_) => None,
            };
            let doing = async {
                match turn {
                    Turn::Goes(number) => engine.carry_out(number, &order).await,
                    Turn::LooksFirst(saved) => engine.ask_github_first(&saved, &order).await,
                }
            };
            tokio::select! {
                // First, because the stop has decided how it ended.
                biased;
                () = engine.wait_for_stop() => match number {
                    Some(number) => engine.lock().stop.outcome(number),
                    None => ActionOutcome::Failed(STOPPING.into()),
                },
                outcome = doing => outcome,
            }
        });
        // The ports can't panic in there, so this is a bug in the engine.
        task.await
            .unwrap_or_else(|_| ActionOutcome::Failed(REPORT.into()))
    }

    /// Gives the deed a number and a place in the queue, or asks the user first.
    fn begin_deed(
        &self,
        order: &Order,
        consent: &Consent,
        quick: &Quick,
    ) -> Result<Turn, ActionOutcome> {
        let mut state = self.lock();
        if !order.errand.is_sound() {
            return Err(ActionOutcome::Failed(unchanged(REPORT)));
        }
        self.may_act(&state, order)?;
        let id = order.id();
        if state.deeds.has(&id) {
            return Err(ActionOutcome::Busy(ON_ITS_WAY.into()));
        }
        // Both can have the same notes.
        if state.deeds.has_review_like(&order.errand.deed) {
            return Err(ActionOutcome::Busy(REVIEW_ON_ITS_WAY.into()));
        }
        let past = state.known.past(&id, Timestamp::now());
        let agreed = state.deeds.knows(order, past);
        let has_agreed = agreed.is_some_and(|ask| ask.is_met_by(consent));
        if past.is_open()
            && !has_agreed
            && let Some(saved) = state.known.get(&id)
        {
            return Ok(Turn::LooksFirst(Box::new(saved.clone())));
        }
        let question = self.question_now(&mut state, order, quick)?;
        let was_asked = state.deeds.was_asked(order, &question);
        if !(was_asked && question.ask.is_met_by(consent)) {
            return Err(state.ask_about(order, question));
        }
        let number = state.next_id();
        state.deeds.add(number, order, question);
        self.publish(&mut state);
        Ok(Turn::Goes(number))
    }

    /// Whether the user still has the login that they saw, and GitHub can be asked.
    fn may_act(&self, state: &State, order: &Order) -> Result<(), ActionOutcome> {
        let past = state.known.past(&order.id(), Timestamp::now());
        let refuse = |why: String| ActionOutcome::Failed(refused(&why, past));
        self.obstacle(state, order)
            .map_or(Ok(()), |why| Err(refuse(why)))
    }

    fn obstacle(&self, state: &State, order: &Order) -> Option<String> {
        if let Err(why) = state.may_act(order.me.as_deref()) {
            return Some(why.into());
        }
        let closed = self.sources().turns(Feed::GitHub).closed();
        closed.map(|why| why.to_string())
    }

    /// What the user has to agree to now, or why the deed can't go out.
    fn question_now(
        &self,
        state: &mut State,
        order: &Order,
        quick: &Quick,
    ) -> Result<Question, ActionOutcome> {
        self.may_act(state, order)?;
        let (deed, now) = (&order.errand.deed, Timestamp::now());
        let past = state.known.past(&order.id(), now);
        let snapshot = self.updates().borrow().clone();
        let next = order.errand.then.as_ref();
        let objection = objection(deed, &snapshot, now)
            .or_else(|| state.objection_to_notes(&order.errand))
            .or_else(|| next.and_then(|next| objection_to_next(next, &snapshot)));
        if let Some(why) = objection {
            // Perhaps we are the ones with the old data.
            self.read_soon(state, deed, None, None);
            return Err(ActionOutcome::Failed(refused(&why, past)));
        }
        let snapshot = with_plans(state, quick.within(snapshot), deed);
        let ask = question_about(&order.errand, &snapshot);
        let ask = ask.ok_or_else(|| ActionOutcome::Failed(unchanged(REPORT)))?;
        let me = order.me.as_deref();
        let doubtful_login = state.known.doubtful_login(me, deed);
        let has_doubtful_review = match deed {
            Deed::Review { pr, .. } => state.known.has_doubtful_review(&order.id(), pr),
            _ => false,
        };
        Ok(Question {
            ask,
            past,
            doubtful_login,
            has_doubtful_review,
        })
    }

    async fn carry_out(&self, number: u64, order: &Order) -> ActionOutcome {
        let text = self.keep_text(order).await;
        if !self.has_its_turn(number).await {
            return ActionOutcome::Failed(unchanged(STOPPING));
        }
        let since = self.time_of_github().await;
        // Again, because it can have waited for long.
        let quick = self.quick_environments(&order.errand.deed).await;
        if let Err(outcome) = self.check_again(number, order, &quick, since) {
            return outcome;
        }
        let Some(end) = self.send_off(number, order).await else {
            return ActionOutcome::Failed(unchanged(STOPPING));
        };
        let outcome = match (&end, order.next()) {
            (End::Made(made), Some(next)) if is_sure(made) => {
                let first = First {
                    text: message(made, &label(&order.errand.deed)),
                    item: words::item(&order.errand.deed, made),
                };
                match self.finish_first(number, order, &end, &next, &first, since) {
                    Ok(()) => self.go_on(number, &next, &first).await,
                    Err(outcome) => outcome,
                }
            }
            _ => self.finish_deed(number, order, &quick, &end),
        };
        if end.made().is_some_and(is_over) {
            self.drop_text(text).await;
        }
        outcome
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
    fn check_again(
        &self,
        number: u64,
        order: &Order,
        quick: &Quick,
        since: Option<Timestamp>,
    ) -> Result<(), ActionOutcome> {
        let mut state = self.lock();
        if state.stop.is_on || state.deeds.is_next(number).is_none() {
            return Err(ActionOutcome::Failed(unchanged(STOPPING)));
        }
        let outcome = match self.question_now(&mut state, order, quick) {
            Ok(question) if state.deeds.is_agreed(number, &question) => {
                self.write_down(&mut state, number, order, since);
                return Ok(());
            }
            Ok(question) => state.ask_about(order, question),
            Err(outcome) => outcome,
        };
        state.deeds.remove(number);
        self.publish(&mut state);
        Err(outcome)
    }

    /// The log and the table of deeds have it from now on. [`Engine::send_off`] waits
    /// until both are on disk. `since` is the time of GitHub.
    fn write_down(&self, state: &mut State, number: u64, order: &Order, since: Option<Timestamp>) {
        let label = label(&order.errand.deed);
        let at = state.log_start_at(number, &label, None);
        let before = state.begin_deed_at(order, &label, at, since);
        state.deeds.begins(number, before);
        self.publish(state);
    }

    /// Sends it once it is on disk. `None` if a stop came before that.
    async fn send_off(&self, number: u64, order: &Order) -> Option<End> {
        if let Err(why) = self.until_written(number).await {
            return Some(End::Not(PortError::NotSent(why)));
        }
        let (trail, is_again) = {
            let mut state = self.lock();
            if state.stop.is_on || state.deeds.is_next(number).is_none() {
                return None;
            }
            state.deeds.send_off(number);
            let saved = state.known.get(&order.id());
            let is_again = saved.is_some_and(|saved| saved.is_one_of_many(Timestamp::now()));
            (saved.map(Trail::of).unwrap_or_default(), is_again)
        };
        Some(self.make(order, trail, is_again).await)
    }

    async fn until_written(&self, number: u64) -> Result<(), String> {
        self.note(number).await.map_err(|why| match why {
            Failure::NotLogged(why) => format!("{NOT_LOGGED} {why}"),
            _ => NOT_LOGGED.into(),
        })?;
        let disk = self.lock().store.clone();
        // What the disk still lacks then says enough.
        let _ = timeout(NOTE_LIMIT, disk.until_idle()).await;
        if disk.lacks(Source::SavedDeeds) {
            return Err(NOT_KNOWN.into());
        }
        Ok(())
    }

    /// Notes how it ended, in the log and in the table of deeds.
    fn note_end(state: &mut State, number: u64, order: &Order, end: &End) {
        let deed = &order.errand.deed;
        let label = label(deed);
        state.log_end(number, &label, &result(end, &label));
        if let Some(before) = state.deeds.take_before(number) {
            state.end_deed(&order.id(), before, end);
        }
        if end.made().is_some_and(is_sure) {
            state.was_made(&order.id());
        }
    }

    fn finish_deed(&self, number: u64, order: &Order, quick: &Quick, end: &End) -> ActionOutcome {
        let mut state = self.lock();
        if state.stop.is_on {
            return state.stop.outcome(number);
        }
        Self::note_end(&mut state, number, order, end);
        state.deeds.is_over(number);
        let deed = &order.errand.deed;
        let past = state.known.past(&order.id(), Timestamp::now());
        let outcome = match end {
            End::Made(made) => {
                let next = order
                    .next()
                    .map(|next| not_sent(&label(&next.errand.deed), ""));
                let since = state.known.since(&order.id());
                outcome_of(deed, made, next.as_deref(), since)
            }
            End::OneOf(made) => ActionOutcome::Made {
                text: words::one_of(&label(deed)),
                item: words::item(deed, made),
                is_whole: false,
            },
            End::Not(why) => ActionOutcome::Failed(refused(&why.to_string(), past)),
            End::Absent(why) => ActionOutcome::Failed(unchanged(why)),
            End::Unclear => match self.question_now(&mut state, order, quick) {
                Ok(question) => state.ask_about(order, question),
                Err(_) => ActionOutcome::Failed(result(end, &label(deed))),
            },
        };
        self.read_soon(&mut state, deed, Some(number), Some(end));
        self.publish(&mut state);
        outcome
    }

    /// Asks GitHub for what the deed is about. Until that is known, no other deed at
    /// the same place goes out.
    fn read_soon(&self, state: &mut State, deed: &Deed, over: Option<u64>, end: Option<&End>) {
        let new = end.and_then(|end| after::item_of(deed, end));
        for item in item(deed).into_iter().chain(new) {
            state.github.read_again(item);
        }
        let engine = self.clone();
        tokio::spawn(async move { engine.read_after(over).await });
    }
}

/// What was read for a merge can be newer than the list, or say more.
fn with_plans(state: &State, mut snapshot: Arc<Snapshot>, deed: &Deed) -> Arc<Snapshot> {
    let (Deed::Merge { pr: id, .. }
    | Deed::SetDraft { pr: id, .. }
    | Deed::AskReviewers { pr: id, .. }
    | Deed::AskCopilot { pr: id, .. }) = deed
    else {
        return snapshot;
    };
    let prs = &mut Arc::make_mut(&mut snapshot).prs;
    if let Some(pr) = prs.iter_mut().find(|pr| pr.id == *id) {
        *pr = state.github.with_plan(pr.clone());
    }
    snapshot
}

/// Whether GitHub has answered for good.
fn is_over(made: &Made) -> bool {
    !matches!(made, Made::Pending(_))
}

/// Whether GitHub is done with it.
fn is_sure(made: &Made) -> bool {
    !matches!(made, Made::Pending(_) | Made::Queued)
}

/// `left` says what should follow but wasn't sent, and `since` how long this is known.
fn outcome_of(deed: &Deed, made: &Made, left: Option<&str>, since: Timestamp) -> ActionOutcome {
    let text = message(made, &label(deed));
    let text = left.map_or(text.clone(), |left| format!("{text} {left}"));
    if let Made::Pending(_) = made {
        return ActionOutcome::Taken { text, since };
    }
    ActionOutcome::Made {
        text,
        item: words::item(deed, made),
        // The other one is a success that the user has to look at.
        is_whole: left.is_none() && *made != Made::DoneOver,
    }
}

impl State {
    /// Whether the user still has the login that they saw.
    pub(super) fn may_act(&self, me: Option<&str>) -> Result<(), &'static str> {
        match (self.github.me_now.as_deref(), me) {
            _ if self.stop.is_on => Err(STOPPING),
            (None, _) => Err(UNKNOWN_LOGIN),
            (now, me) if now != me => Err(OTHER_LOGIN),
            _ => Ok(()),
        }
    }

    fn ask_about(&mut self, order: &Order, question: Question) -> ActionOutcome {
        let shown = with_past(&question, &order.errand.deed, Timestamp::now());
        self.deeds.asks(order, question);
        match shown {
            Ask::Yes(question) => ActionOutcome::NeedsConfirmation(question),
            Ask::Word { question, word } => ActionOutcome::NeedsTyped { question, word },
        }
    }
}
