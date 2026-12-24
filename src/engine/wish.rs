//! Changes that wait until Jira has answered another change of the same story.
//!
//! Jira never gets two changes of a story at the same time, nor two that need
//! each other's result: see [`State::has_to_wait`]. The board shows a
//! waiting change at once. Actions name absolute places, so a newer one of the
//! same kind replaces the one that waits. If the change before was not
//! confirmed, all that builds on it is dropped.

use std::mem::{self, discriminant};

use tokio::sync::oneshot::{Receiver, Sender, channel};
use uuid::Uuid;

use super::board::Step;
use super::change::{Asked, Change, Refusal};
use super::state::State;
use super::text::{self, Label};
use super::undo::Undo;
use crate::domain::{Action, StoryKey};
use crate::protocol::ActionOutcome;

/// What the caller of a waiting change hears once the waiting is over.
pub enum Turn {
    /// It is among the changes now and can be sent.
    Go,
    End(ActionOutcome),
}

pub struct Wish {
    /// How the board should look after it. An undo of an unfinished change has
    /// no steps yet: the board just does not show that change.
    pub change: Change,
    pub action: Action,
    pub asked: Asked,
    /// For an undo, once the change that it undoes is done.
    pub undo: Option<Undo>,
    tell: Sender<Turn>,
    turn: Option<Receiver<Turn>>,
}

impl Wish {
    fn new(change: Change, action: Action, asked: Asked) -> Self {
        let (tell, turn) = channel();
        Self {
            change,
            action,
            asked,
            undo: None,
            tell,
            turn: Some(turn),
        }
    }

    /// The caller may have left, and that is fine.
    fn end(self, outcome: ActionOutcome) {
        let _ = self.tell.send(Turn::End(outcome));
    }

    /// Whether `newer` says where the stories go instead of this one. The
    /// other clients want to hear what became of theirs.
    fn is_replaced_by(&self, newer: &Self) -> bool {
        self.change.undoes.is_none()
            && self.change.client == newer.change.client
            && discriminant(&self.action) == discriminant(&newer.action)
            && self.change.keys == newer.change.keys
    }
}

/// For an action of which the user hears in another way.
fn nothing_to_tell() -> ActionOutcome {
    ActionOutcome::Done(String::new())
}

/// Whether an undo by this client drops the waiting change: it is one of its own
/// for the `keys`, or builds on what was `dropped` so far.
pub fn is_dropped(
    change: &Change,
    client: Option<Uuid>,
    keys: &[StoryKey],
    dropped: &mut Vec<StoryKey>,
) -> bool {
    let is_meant = change.client == client && overlap(&change.keys, keys);
    // An undo is about a change that was sent, so it does not.
    let builds_on = change.undoes.is_none() && overlap(&change.keys, dropped);
    if is_meant || builds_on {
        dropped.extend(change.keys.iter().cloned());
    }
    is_meant || builds_on
}

pub fn overlap(a: &[StoryKey], b: &[StoryKey]) -> bool {
    a.iter().any(|key| b.contains(key))
}

pub fn unique<'a>(keys: impl Iterator<Item = &'a StoryKey>) -> Vec<StoryKey> {
    let mut unique: Vec<StoryKey> = Vec::new();
    for key in keys {
        if !unique.contains(key) {
            unique.push(key.clone());
        }
    }
    unique
}

/// Ends all of them. Each client hears why only once, for all of its stories.
pub fn end_all(wishes: Vec<Wish>, why: impl Fn(&[StoryKey]) -> String) {
    let mut left = wishes;
    while let Some(first) = left.first() {
        let client = first.change.client;
        let (same, others): (Vec<Wish>, Vec<Wish>) = left
            .into_iter()
            .partition(|wish| wish.change.client == client);
        let keys = unique(same.iter().flat_map(|wish| &wish.change.keys));
        let mut outcome = ActionOutcome::Failed(why(&keys));
        for wish in same {
            wish.end(mem::replace(&mut outcome, nothing_to_tell()));
        }
        left = others;
    }
}

impl State {
    /// Whether an earlier change of one of these stories is not finished.
    pub fn is_busy(&self, keys: &[StoryKey]) -> bool {
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let mut earlier = self.changes.iter().chain(waiting);
        earlier.any(|change| overlap(&change.keys, keys))
    }

    /// Lets the change wait for its turn. Returns its number.
    pub fn wait(&mut self, change: Change, action: Action, asked: Asked) -> u64 {
        let id = change.id;
        let mut wish = Wish::new(change, action, asked);
        wish.undo = self.undo_of(&wish.change);
        // Only the last one: those after it build on it.
        let shares = |old: &Wish| overlap(&old.change.keys, &wish.change.keys);
        let last = self.wishes.iter().rposition(shares);
        if let Some(at) = last.filter(|at| self.wishes[*at].is_replaced_by(&wish)) {
            let old = self.wishes.remove(at);
            let steps = wish.change.steps.iter_mut().zip(&old.change.steps);
            steps.for_each(|(step, earlier)| step.take_over(earlier));
            old.end(nothing_to_tell());
        }
        self.wishes.push(wish);
        id
    }

    /// What the caller has to wait for; `None` if the change can be sent now.
    pub fn turn_of(&mut self, id: u64) -> Option<Receiver<Turn>> {
        let mut wishes = self.wishes.iter_mut();
        wishes.find(|wish| wish.change.id == id)?.turn.take()
    }

    /// Starts every change that has nothing left to wait for.
    pub fn start_waiting(&mut self) {
        while let Some(at) = self.next_ready() {
            let wish = self.wishes.remove(at);
            let keys = wish.change.keys.clone();
            let turn = match self.on_turn(&wish) {
                Ok(Some(change)) => {
                    self.start(change);
                    Turn::Go
                }
                Ok(None) => Turn::End(nothing_to_tell()),
                Err(refusal) => {
                    if matches!(refusal, Refusal::Later(..)) {
                        self.await_answer(&wish.change);
                    }
                    self.drop_after(&keys);
                    Turn::End(self.refuse(refusal))
                }
            };
            let _ = wish.tell.send(turn);
        }
    }

    /// The order in which they go. An undo goes first once no older one of its
    /// stories waits: later changes would hide the place that it starts from.
    fn in_order(&self) -> Vec<usize> {
        let mut left: Vec<usize> = (0..self.wishes.len()).collect();
        let mut order = Vec::new();
        while !left.is_empty() {
            let is_first_undo = |place: &usize| {
                let wish = &self.wishes[left[*place]];
                let mut older = left[..*place].iter().map(|at| &self.wishes[*at]);
                wish.undo.is_some()
                    && !older.any(|older| overlap(&older.change.keys, &wish.change.keys))
            };
            let next = (0..left.len()).find(is_first_undo);
            order.push(left.remove(next.unwrap_or(0)));
        }
        order
    }

    /// The first one without an unfinished or older change that it waits for.
    fn next_ready(&self) -> Option<usize> {
        let is_undo = |at: &usize| self.wishes[*at].undo.is_some();
        self.in_order().into_iter().find(|at| {
            let wish = &self.wishes[*at];
            let keys = &wish.change.keys;
            let mut running = self.changes.iter();
            let mut older = self.wishes[..*at].iter();
            let older_places = if is_undo(at) { 0 } else { *at };
            !running.any(|change| overlap(&change.keys, keys))
                && !older.any(|wish| overlap(&wish.change.keys, keys))
                && !self.has_to_wait(&self.steps_from_now(wish), older_places)
        })
    }

    /// Drops all that waits for one of these stories, and what builds on that.
    /// An undo that knows its way back does not need what failed.
    pub fn drop_after(&mut self, keys: &[StoryKey]) {
        let dropped = self.take_after(keys, |_| false);
        self.end_unsent(dropped, text::not_sent_after);
    }

    /// Takes out what `drop_after` drops, and also those that `is_meant` and
    /// what builds on them.
    pub fn take_after(&mut self, keys: &[StoryKey], is_meant: impl Fn(&Wish) -> bool) -> Vec<Wish> {
        let mut keys = keys.to_vec();
        let builds_on = self.wishes.extract_if(.., |wish| {
            let needs_it = wish.undo.is_none() && overlap(&wish.change.keys, &keys);
            let builds_on = needs_it || is_meant(wish);
            if builds_on {
                keys.extend(wish.change.keys.iter().cloned());
            }
            builds_on
        });
        builds_on.collect()
    }

    /// Drops what this client wants for these stories, and what builds on that.
    /// Returns the stories of its dropped changes, which the caller tells. If it
    /// only tells of those in `told`, the client hears of the others here.
    pub fn take_back(
        &mut self,
        client: Option<Uuid>,
        keys: &[StoryKey],
        told: &[StoryKey],
    ) -> Vec<StoryKey> {
        let mut all: Vec<StoryKey> = Vec::new();
        let dropped = self
            .wishes
            .extract_if(.., |wish| is_dropped(&wish.change, client, keys, &mut all));
        let (mut ours, others): (Vec<_>, Vec<_>) =
            dropped.partition(|wish| wish.change.client == client);
        self.end_unsent(others, text::not_sent_after);
        let keys = unique(ours.iter().flat_map(|wish| &wish.change.keys));
        let is_told = told.is_empty() || keys.iter().all(|key| told.contains(key));
        if let Some(last) = ours.pop_if(|_| !is_told) {
            last.end(ActionOutcome::Done(text::one_line(&text::dropped(&keys))));
        }
        for wish in ours {
            wish.end(nothing_to_tell());
        }
        keys
    }

    /// Drops all that waits, because the engine stops.
    pub fn drop_waiting(&mut self) {
        let dropped = mem::take(&mut self.wishes);
        self.end_unsent(dropped, text::not_sent);
    }

    /// If the client has left, only the log can still tell of its change.
    pub fn end_unsent(&mut self, wishes: Vec<Wish>, why: impl Fn(&[StoryKey]) -> String) {
        let changes = wishes.iter().map(|wish| &wish.change);
        for change in changes.filter(|change| change.client.is_none()) {
            self.log_action(&change.label, &why(&change.keys));
        }
        end_all(wishes, why);
    }

    /// The way back for an undo of a finished change.
    fn undo_of(&self, change: &Change) -> Option<Undo> {
        let list = self.undo.get(&change.client?)?;
        list.iter()
            .find(|undo| Some(undo.id) == change.undoes)
            .cloned()
    }

    /// Gives a waiting undo its way back, once the change before it is done.
    /// Jira may have refused some of the stories.
    pub fn hand_to_undo(&mut self, undo: &Undo) {
        let way = undo.back.way_back(&self.board);
        let steps = way.map(|way| way.steps).unwrap_or_default();
        for wish in &mut self.wishes {
            if wish.change.undoes == Some(undo.id) {
                wish.undo = Some(undo.clone());
                wish.change.keys = undo.back.keys();
                wish.change.label = Label::refused_undo(&wish.change.keys);
                wish.change.steps = steps.clone().into();
            }
        }
    }

    /// The steps that the board shows although Jira has not taken them.
    pub fn shown_steps(&self) -> impl Iterator<Item = &Step> {
        let is_undone = |change: &&Change| {
            let mut undos = self.wishes.iter().filter_map(|wish| wish.change.undoes);
            !undos.any(|id| id == change.id)
        };
        let order = self.in_order().into_iter();
        let waiting = order.map(|at| &self.wishes[at].change);
        let running = self.changes.iter().filter(is_undone);
        running.chain(waiting).flat_map(|change| &change.steps)
    }

    /// Every story with an unfinished change, once.
    pub fn pending(&self) -> Vec<StoryKey> {
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let changes = self.changes.iter().chain(waiting);
        unique(changes.flat_map(|change| &change.keys))
    }
}
