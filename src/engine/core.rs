//! The engine: the lock around the state, and the way of an action.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use tokio::sync::oneshot::Receiver;
use tokio::sync::watch;
use tokio::time::Instant;
use uuid::Uuid;

use super::board::Step;
use super::call::{Call, Reply};
use super::change::Progress;
use super::create::Desk;
use super::edit::Latest;
use super::failure::Failure;
use super::hosting::Host;
use super::pace::MIN_PAUSE;
use super::sessions::Terminals;
use super::state::State;
use super::sync::{Round, Sources, ask};
use super::text::{ACCOUNT_CHANGED, REPORT, STOPPING};
use super::undoing::Patience;
use super::wish::Turn;
use crate::domain::{Action, Ages, ItemRef, JiraAccount, Snapshot};
use crate::ports::{CHANGE_LIMIT, Ports};
use crate::protocol::ActionOutcome;
use crate::store::Store;

/// How long a change may take, and also the check after it.
pub(super) const CALL_LIMIT: Duration = CHANGE_LIMIT;

/// The number of a change and what it waits for, if anything, or how it ended
/// already.
type Begun = Result<(u64, Option<Receiver<Turn>>), ActionOutcome>;

/// A handle to the engine. Clones share the same state.
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

/// The same, but it keeps no engine alive. It is for what the engine has itself.
#[derive(Clone)]
pub(super) struct WeakEngine(Weak<Shared>);

impl WeakEngine {
    pub fn upgrade(&self) -> Option<Engine> {
        let shared = self.0.upgrade()?;
        Some(Engine { shared })
    }
}

struct Shared {
    ports: Ports,
    sources: Sources,
    /// Never locked across an await.
    state: Mutex<State>,
    updates: watch::Sender<Arc<Snapshot>>,
    /// When the services last answered, if that is all there is to tell.
    ages: watch::Sender<Ages>,
    /// Wakes the callers that wait for Jira.
    stopped: watch::Sender<bool>,
    /// The number of the login that counts. Only changed under the lock of the
    /// state.
    logins: watch::Sender<u64>,
    /// The same for GitHub, which has a login of its own.
    github_logins: watch::Sender<u64>,
    terminals: Terminals,
    /// When a snapshot may have the next news of the sessions.
    next_news: tokio::sync::Mutex<Instant>,
    /// Where drafts are. Without it, nobody can write new stories.
    desk: OnceLock<Arc<Desk>>,
    /// The works of agents. Without it, there are none.
    host: OnceLock<Arc<Host>>,
    /// Held by whoever changes a sprint: one at a time, since a change has several
    /// steps.
    sprint_turn: tokio::sync::Mutex<()>,
}

impl Engine {
    /// Starts with the last data in the store. Nothing is fetched before [`Engine::sync`].
    pub fn new(ports: Ports, store: Store, demo: bool) -> Self {
        Self::with_pause(ports, store, demo, MIN_PAUSE)
    }

    /// `min_pause` lies between two fetches of a source.
    fn with_pause(ports: Ports, store: Store, demo: bool, min_pause: Duration) -> Self {
        let state = State::load(store, demo, &ports.jira.current().account);
        let updates = watch::Sender::new(Arc::new(state.snapshot()));
        Self {
            shared: Arc::new(Shared {
                ports,
                sources: Sources::new(min_pause),
                state: Mutex::new(state),
                updates,
                ages: watch::Sender::default(),
                stopped: watch::Sender::new(false),
                logins: watch::Sender::new(1),
                github_logins: watch::Sender::new(1),
                terminals: Terminals::default(),
                next_news: tokio::sync::Mutex::new(Instant::now()),
                desk: OnceLock::new(),
                host: OnceLock::new(),
                sprint_turn: tokio::sync::Mutex::default(),
            }),
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.shared.updates.subscribe()
    }

    /// Tells when the services answered without news. Snapshots have their own ages.
    pub(super) fn subscribe_ages(&self) -> watch::Receiver<Ages> {
        self.shared.ages.subscribe()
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
        let begun = {
            let mut state = self.lock();
            match state.edit_to_undo(client, &action) {
                Some(edit) => Err(edit),
                None => Ok(self.begin(&mut state, client, request, action, confirmed)),
            }
        };
        self.end(client, begun).await
    }

    /// The same for an action that is only meant for this account. If another one
    /// counts by now, nothing happens.
    pub async fn act_for(
        &self,
        account: Option<&JiraAccount>,
        client: Uuid,
        request: u64,
        action: Action,
        confirmed: bool,
    ) -> ActionOutcome {
        let begun = {
            let mut state = self.lock();
            if state.whose.account.as_ref() != account {
                return ActionOutcome::Failed(ACCOUNT_CHANGED.into());
            }
            match state.edit_to_undo(client, &action) {
                Some(edit) => Err(edit),
                None => Ok(self.begin(&mut state, client, request, action, confirmed)),
            }
        };
        self.end(client, begun).await
    }

    /// An edit isn't one of the changes that wait for each other, so it has its
    /// own way back.
    async fn end(&self, client: Uuid, begun: Result<Begun, Latest>) -> ActionOutcome {
        let latest = match begun {
            Ok(begun) => return self.follow(begun).await,
            Err(latest) => latest,
        };
        let engine = self.clone();
        let task = tokio::spawn(async move { engine.undo_edit(client, latest).await });
        task.await
            .unwrap_or_else(|_| ActionOutcome::Failed(REPORT.into()))
    }

    async fn follow(&self, begun: Begun) -> ActionOutcome {
        let (id, turn) = match begun {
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

    /// What this client has in front of it, or nothing certain. Also tells that
    /// it is there.
    pub fn show_client(&self, client: Uuid, item: Option<ItemRef>) {
        self.lock().github.show(client, item);
    }

    /// Drops what this client could undo, and what it looked at.
    pub fn forget_client(&self, client: Uuid) {
        let mut state = self.lock();
        state.forget_client(client);
        state.github.forget_client(client);
        state.deeds.forget_client(client);
    }

    /// How many sessions a stop of the engine would end.
    pub fn busy_sessions(&self) -> usize {
        self.lock().busy_sessions()
    }

    /// Publishes nothing if it only asks the user.
    fn begin(
        &self,
        state: &mut State,
        client: Uuid,
        request: u64,
        action: Action,
        confirmed: bool,
    ) -> Begun {
        let begun = state.begin(client, request, action, confirmed);
        if !matches!(begun, Err(ActionOutcome::NeedsConfirmation(_))) {
            self.publish(state);
        }
        begun.map(|id| (id, state.turn_of(id)))
    }

    async fn run(&self, id: u64) -> ActionOutcome {
        let outcome = tokio::select! {
            outcome = self.send(id) => outcome,
            outcome = self.until_account_changed(id) => outcome,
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
        let mut patience = Patience::default();
        while let Some(step) = self.next_step(id) {
            match self.call(id, &step).await {
                Ok(reply) => self.taken(id, &step, reply).await,
                Err(failure) if self.waited_for_lists(id, &failure, &mut patience).await => {}
                Err(failure) => {
                    let needs_check = failure.needs_check();
                    self.lock().answered(id, Progress::Failed(failure));
                    let check = if needs_check {
                        self.check_jira().await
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
        let (jira, call) = {
            let mut state = self.lock();
            let jira = self.jira_now(&mut state);
            (jira, state.send_off(id, step)?)
        };
        if call == Call::Nothing {
            return Ok(Reply::Ranked);
        }
        match ask(CALL_LIMIT, async move { call.send(&*jira).await }).await {
            Ok(answer) => {
                let mut state = self.lock();
                state.heard(&answer.as_ref().map_err(|failed| failed.error.clone()));
                answer.map_err(|failed| state.not_taken(id, failed))
            }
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
        let synced = (is_refused || !has_place) && self.check_jira().await == Round::Worked;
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
        if let Some(outcome) = state.ended(id) {
            return outcome;
        }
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

    /// The last snapshot gets the new ages too, for clients that come later.
    pub(super) fn publish_ages(&self, ages: Ages) {
        if self.updates().borrow().ages() == ages {
            return;
        }
        self.updates().send_if_modified(|snapshot| {
            Arc::make_mut(snapshot).take_ages(&ages);
            false
        });
        self.shared.ages.send_replace(ages);
    }

    pub(super) fn updates(&self) -> &watch::Sender<Arc<Snapshot>> {
        &self.shared.updates
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        // Going on with the last state is better than stopping for good.
        let state = self.shared.state.lock();
        state.unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stopped(&self) -> &watch::Sender<bool> {
        &self.shared.stopped
    }

    pub(super) fn logins(&self) -> &watch::Sender<u64> {
        &self.shared.logins
    }

    pub(super) fn github_logins(&self) -> &watch::Sender<u64> {
        &self.shared.github_logins
    }

    pub(super) fn terminals(&self) -> &Terminals {
        &self.shared.terminals
    }

    pub(super) fn next_news(&self) -> &tokio::sync::Mutex<Instant> {
        &self.shared.next_news
    }

    pub(super) fn ports(&self) -> &Ports {
        &self.shared.ports
    }

    pub(super) fn desk(&self) -> Option<Arc<Desk>> {
        self.shared.desk.get().cloned()
    }

    /// Fails if there is one already.
    pub(super) fn set_desk(&self, desk: Desk) -> Result<(), Arc<Desk>> {
        self.shared.desk.set(Arc::new(desk))
    }

    pub(super) fn weak(&self) -> WeakEngine {
        WeakEngine(Arc::downgrade(&self.shared))
    }

    pub(super) fn host(&self) -> Option<Arc<Host>> {
        self.shared.host.get().cloned()
    }

    /// The first one counts.
    pub(super) fn set_host(&self, host: Host) {
        let _ = self.shared.host.set(Arc::new(host));
    }

    pub(super) fn sprint_turn(&self) -> &tokio::sync::Mutex<()> {
        &self.shared.sprint_turn
    }

    pub(super) fn sources(&self) -> &Sources {
        &self.shared.sources
    }
}

#[cfg(test)]
mod tests;
