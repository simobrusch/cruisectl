//! Which change an undo takes back, and the checks before it starts.

use std::collections::VecDeque;

use uuid::Uuid;

use super::change::{Asked, Change, Plan, Progress, Refusal};
use super::state::State;
use super::text::{self, Label};
use super::undo::Undo;
use super::wish::overlap;
use crate::domain::StoryKey;

impl State {
    /// Undoes the latest change of the client, also one that is not finished.
    /// After a yes, it is the change that the question was about.
    pub fn plan_undo(&mut self, asked: Asked) -> Result<Plan, Refusal> {
        let question = asked.client.map(|client| (client, asked.request));
        let meant = question.and_then(|question| self.questions.remove(&question));
        if let Some(meant) = meant.filter(|_| asked.confirmed) {
            return self.undo_meant(asked, &meant);
        }
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let unfinished = self.changes.iter().chain(waiting);
        let ours = unfinished.filter(|change| change.client == asked.client);
        let latest = ours.max_by_key(|change| change.id);
        if let Some((undoes, keys)) = latest.map(|latest| (latest.undoes, latest.keys.clone())) {
            return if undoes.is_none() {
                Ok(self.undo_unfinished(asked, &keys))
            } else {
                let key = keys.into_iter().next();
                Err(Refusal::Busy(key.unwrap_or(StoryKey(String::new()))))
            };
        }
        let undone = asked.client.and_then(|client| self.undo.get(&client));
        let Some(undo) = undone.and_then(|list| list.last()).cloned() else {
            let label = Label::refused_undo(&[]);
            return Err(Refusal::No(label, text::NOTHING_TO_UNDO.into()));
        };
        self.start_undo(asked, &undo)
    }

    fn start_undo(&mut self, asked: Asked, undo: &Undo) -> Result<Plan, Refusal> {
        let change = self.undo_change(asked, undo)?;
        Ok(if self.has_to_wait(&change.steps, 0) {
            Plan::Wait(change)
        } else {
            Plan::Start(change)
        })
    }

    fn undo_meant(&mut self, asked: Asked, meant: &Undo) -> Result<Plan, Refusal> {
        let list = asked.client.and_then(|client| self.undo.get(&client));
        if list.is_some_and(|list| list.iter().any(|undo| undo.id == meant.id)) {
            return self.start_undo(asked, meant);
        }
        let keys = meant.back.keys();
        let why = text::too_late_to_undo(&keys);
        Err(Refusal::No(Label::refused_undo(&keys), why))
    }

    /// Drops what was not sent, and takes back what is on its way.
    fn undo_unfinished(&mut self, asked: Asked, keys: &[StoryKey]) -> Plan {
        let running = self.running_of(asked.client, keys).cloned();
        let named = running.as_ref().map_or(&[][..], |running| &running.keys);
        // What waits for any of its stories builds on it.
        let keys = running.as_ref().map_or(keys, |running| &running.keys);
        let dropped = self.take_back(asked.client, keys, named);
        running.map_or_else(
            || Plan::Nothing(text::one_line(&text::dropped(&dropped))),
            |running| Plan::Wait(waiting_undo(asked, &running)),
        )
    }

    /// The latest change of the client on its way that moves one of these
    /// stories and can be undone.
    fn running_of(&self, client: Option<Uuid>, keys: &[StoryKey]) -> Option<&Change> {
        let changes = self.changes.iter().filter(|change| {
            change.client == client && change.undoes.is_none() && overlap(&change.keys, keys)
        });
        changes.max_by_key(|change| change.id)
    }

    pub fn undo_change(&mut self, asked: Asked, undo: &Undo) -> Result<Change, Refusal> {
        let way = undo.back.way_back(&self.board).map_err(|why| {
            if let Some(client) = asked.client {
                self.forget_undo(client, undo.id);
            }
            Refusal::No(Label::refused_undo(&undo.back.keys()), why)
        })?;
        let change = Change {
            id: asked.id,
            client: asked.client,
            label: Label::undo(&way.keys, &way.place),
            place: way.place,
            keys: way.keys,
            steps: way.steps.into(),
            done: Vec::new(),
            progress: Progress::NotSent,
            back: None,
            sent_from: None,
            refused: Vec::new(),
            undoes: Some(undo.id),
        };
        let admitted = self.admit(change, asked, &self.board.stories);
        if let (Err(Refusal::Ask(_)), Some(client)) = (&admitted, asked.client) {
            let question = (client, asked.request);
            self.questions.insert(question, undo.clone());
        }
        admitted
    }
}

/// Its steps are only known once the change that it undoes is done.
fn waiting_undo(asked: Asked, undone: &Change) -> Change {
    Change {
        id: asked.id,
        client: asked.client,
        label: Label::refused_undo(&undone.keys),
        place: String::new(),
        keys: undone.keys.clone(),
        steps: VecDeque::new(),
        done: Vec::new(),
        progress: Progress::NotSent,
        back: None,
        sent_from: None,
        refused: Vec::new(),
        undoes: Some(undone.id),
    }
}
