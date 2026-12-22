//! The engine: the lock around the state, and the way of an action.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::oneshot::Receiver;
use tokio::sync::watch;
use uuid::Uuid;

use super::board::Step;
use super::call::{Call, Reply};
use super::change::Progress;
use super::failure::Failure;
use super::state::State;
use super::sync::{Round, Sources, ask};
use super::text::STOPPING;
use super::wish::Turn;
use crate::domain::{Action, Snapshot};
use crate::ports::Ports;
use crate::protocol::ActionOutcome;
use crate::store::Store;

pub(super) const PORT_TIMEOUT: Duration = Duration::from_secs(20);

/// A handle to the engine. Clones share the same state.
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

struct Shared {
    ports: Ports,
    sources: Sources,
    /// Never locked across an await.
    state: Mutex<State>,
    updates: watch::Sender<Arc<Snapshot>>,
    /// Wakes the callers that wait for Jira.
    stopped: watch::Sender<bool>,
}

impl Engine {
    /// Starts with the last data in the store. Nothing is fetched before [`Engine::sync`].
    pub fn new(ports: Ports, store: Store, demo: bool) -> Self {
        let state = State::load(store, demo);
        let updates = watch::Sender::new(Arc::new(state.snapshot()));
        Self {
            shared: Arc::new(Shared {
                ports,
                sources: Sources::default(),
                state: Mutex::new(state),
                updates,
                stopped: watch::Sender::new(false),
            }),
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.shared.updates.subscribe()
    }

    /// Shows the action at once and returns when Jira has answered. It goes on
    /// even if the caller stops waiting. A client answers a question with the
    /// same `request` number and `confirmed`. Needs a Tokio runtime.
    pub async fn act(
        &self,
        client: Uuid,
        request: u64,
        action: Action,
        confirmed: bool,
    ) -> ActionOutcome {
        let (id, turn) = match self.begin(client, request, action, confirmed) {
            Ok(begun) => begun,
            Err(outcome) => return outcome,
        };
        let engine = self.clone();
        let task = tokio::spawn(async move {
            match turn {
                Some(turn) => match turn.await {
                    Ok(Turn::Go) => engine.run(id).await,
                    Ok(Turn::End(outcome)) => outcome,
                    Err(_) => ActionOutcome::Failed(STOPPING.into()),
                },
                None => engine.run(id).await,
            }
        });
        // `send` catches panics of the port, so this is a bug in the engine.
        task.await
            .unwrap_or_else(|_| self.finish(id, Round::default()))
    }

    /// Drops what this client could undo.
    pub fn forget_client(&self, client: Uuid) {
        self.lock().forget_client(client);
    }

    /// How many agents a stop of the engine would interrupt.
    pub fn busy_sessions(&self) -> usize {
        self.lock().busy_sessions()
    }

    /// The number of the change and what it waits for, if anything. Publishes
    /// nothing if it only asks the user.
    fn begin(
        &self,
        client: Uuid,
        request: u64,
        action: Action,
        confirmed: bool,
    ) -> Result<(u64, Option<Receiver<Turn>>), ActionOutcome> {
        let mut state = self.lock();
        let begun = state.begin(client, request, action, confirmed);
        if !matches!(begun, Err(ActionOutcome::NeedsConfirmation(_))) {
            self.publish(&mut state);
        }
        begun.map(|id| (id, state.turn_of(id)))
    }

    async fn run(&self, id: u64) -> ActionOutcome {
        let outcome = tokio::select! {
            outcome = self.send(id) => outcome,
            () = self.wait_for_stop() => self.lock().stop.outcome(id),
        };
        if self.lock().has_doubts() {
            // The user need not wait for this.
            let engine = self.clone();
            tokio::spawn(async move { engine.check_orders().await });
        }
        outcome
    }

    async fn send(&self, id: u64) -> ActionOutcome {
        while let Some(step) = self.next_step(id) {
            match self.call(id, &step).await {
                Ok(reply) => self.taken(id, &step, reply).await,
                Err(failure) => {
                    let needs_check = failure.needs_check(&step);
                    self.lock().answered(id, Progress::Failed(failure));
                    let check = if needs_check {
                        self.sync_jira().await
                    } else {
                        Round::default()
                    };
                    return self.finish(id, check);
                }
            }
        }
        self.finish(id, Round::default())
    }

    async fn call(&self, id: u64, step: &Step) -> Result<Reply, Failure> {
        if self.lock().needs_no_call(step) {
            return Ok(Reply::Ranked);
        }
        self.note(id).await?;
        let call = self.lock().send_off(id, step)?;
        if call == Call::Nothing {
            return Ok(Reply::Ranked);
        }
        let jira = self.ports().jira.clone();
        match ask(async move { call.send(&*jira).await }).await {
            Ok(answer) => answer.map_err(Failure::Port),
            Err(_) => Err(Failure::NoAnswer),
        }
    }

    /// Jira took the step, or refused every story of it.
    async fn taken(&self, id: u64, step: &Step, reply: Reply) {
        let is_refused = matches!(&reply, Reply::Planned(refused) if !refused.is_empty());
        let (is_made, has_place) = {
            let mut state = self.lock();
            let is_made = state.took(id, reply);
            let has_place = !matches!(step, Step::Rank { .. }) || state.fits(step);
            // The refused cards go back at once.
            if is_refused && !state.stop.is_on {
                self.publish(&mut state);
            }
            (is_made, has_place)
        };
        // If the neighbor of a rank has left since, or someone else moved a
        // refused story, only Jira knows the place.
        let synced = (is_refused || !has_place) && self.sync_jira().await == Round::Worked;
        self.change(|state| {
            if is_made {
                state.step_done(id, synced);
            }
        });
    }

    fn next_step(&self, id: u64) -> Option<Step> {
        self.lock().next_step(id)
    }

    fn finish(&self, id: u64, check: Round) -> ActionOutcome {
        let mut state = self.lock();
        if state.stop.is_on {
            return state.stop.outcome(id);
        }
        let outcome = state.finish(id, check);
        self.publish(&mut state);
        outcome
    }

    /// Changes the state and publishes it, so that no change goes unseen.
    /// After a stop it does neither.
    pub(super) fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        if !state.stop.is_on {
            change(&mut state);
            self.publish(&mut state);
        }
    }

    /// Takes the locked state, so that snapshots go out in order.
    pub(super) fn publish(&self, state: &mut State) {
        state.revision += 1;
        let snapshot = Arc::new(state.snapshot());
        self.shared.updates.send_replace(snapshot);
        self.save(&state.store);
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        // Going on with the last state is better than stopping for good.
        let state = self.shared.state.lock();
        state.unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stopped(&self) -> &watch::Sender<bool> {
        &self.shared.stopped
    }

    pub(super) fn ports(&self) -> &Ports {
        &self.shared.ports
    }

    pub(super) fn sources(&self) -> &Sources {
        &self.shared.sources
    }
}

#[cfg(test)]
mod tests;
