//! Which change an undo takes back, and the checks before it starts.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::{Instant, sleep};
use uuid::Uuid;

use super::board::Step;
use super::change::{Asked, Change, Plan, Progress, Refusal};
use super::core::Engine;
use super::failure::Failure;
use super::questions::nothing_to_undo;
use super::state::State;
use super::text::{self, Label};
use super::undo::{Back, Undo};
use super::wish::{is_dropped, overlap, unique};
use crate::domain::{Action, StoryKey};
use crate::ports::PortError;
use crate::protocol::UndoOffer;

/// How long a half done undo waits in all until Jira's lists agree.
const PATIENCE: Duration = Duration::from_secs(10);
/// Every try reads the lists.
const PAUSE: Duration = Duration::from_secs(2);

/// Until when an undo tries again. It counts from the first time that it had to.
#[derive(Default)]
pub struct Patience(Option<Instant>);

impl Patience {
    fn allows_another_try(&mut self) -> bool {
        let next = Instant::now() + PAUSE;
        next <= *self.0.get_or_insert_with(|| Instant::now() + PATIENCE)
    }
}

/// The last thing that a client did.
enum Latest<'a> {
    Unfinished(&'a Change),
    Finished(&'a Undo),
}

impl Latest<'_> {
    fn id(&self) -> u64 {
        match self {
            Self::Unfinished(change) => change.id,
            Self::Finished(undo) => undo.id,
        }
    }

    /// What it did, without older changes that would go back with it.
    fn what(&self) -> String {
        match self {
            Self::Unfinished(change) => {
                let moved = change.back.as_ref().map(Back::keys).unwrap_or_default();
                text::what_moved(&moved, &change.place)
            }
            Self::Finished(undo) => undo.what.clone(),
        }
    }
}

impl Engine {
    /// What this client can undo now.
    pub fn undo_offer(&self, client: Uuid) -> Option<UndoOffer> {
        self.lock().undo_offer(client)
    }

    /// Waits for a moment if the rest of an undo may have failed only because
    /// Jira's lists don't agree yet. An old list can also look like a change of
    /// someone else. Returns `false` if there is no use in another try.
    pub(super) async fn waited_for_lists(
        &self,
        id: u64,
        failure: &Failure,
        patience: &mut Patience,
    ) -> bool {
        let is_early = matches!(
            failure,
            Failure::Port(PortError::NotYet(_) | PortError::Changed { .. })
        );
        if !is_early || !self.lock().is_half_undone(id) || !patience.allows_another_try() {
            return false;
        }
        self.change(|state| state.put_back_later(id, failure));
        sleep(PAUSE).await;
        true
    }
}

impl State {
    fn undo_offer(&self, client: Uuid) -> Option<UndoOffer> {
        if let Some((number, edit)) = self.latest_edit(client) {
            return edit.offer(number);
        }
        match self.latest_of(client)? {
            Latest::Finished(undo) => Some(UndoOffer {
                change: undo.id,
                request: undo.request,
                what: undo.what.clone(),
            }),
            // Nobody can undo an undo.
            Latest::Unfinished(change) if change.undoes.is_some() => None,
            Latest::Unfinished(change) => Some(UndoOffer {
                change: change.id,
                request: change.request,
                what: self.what_goes_back(change),
            }),
        }
    }

    /// The number of what this client moved last.
    pub(super) fn latest_move(&self, client: Uuid) -> Option<u64> {
        self.latest_of(client).map(|latest| latest.id())
    }

    /// What this client moved last. What moves nothing does not count.
    fn latest_of(&self, client: Uuid) -> Option<Latest<'_>> {
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let ours = self.changes.iter().chain(waiting).filter(|change| {
            change.client == Some(client) && (change.undoes.is_some() || change.back.is_some())
        });
        let unfinished = ours.max_by_key(|change| change.id);
        let finished = self.undo.get(&client).and_then(|list| list.last());
        match (unfinished, finished) {
            (Some(change), Some(undo)) if undo.id > change.id => Some(Latest::Finished(undo)),
            (Some(change), _) => Some(Latest::Unfinished(change)),
            (None, undo) => undo.map(Latest::Finished),
        }
    }

    /// For the user, all that an undo of this unfinished change takes back.
    fn what_goes_back(&self, latest: &Change) -> String {
        let client = latest.client;
        let running = self.running_of(client, &latest.keys);
        let keys = running.map_or(&latest.keys, |running| &running.keys);
        let mut dropped = Vec::new();
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let waiting = waiting.filter(|change| is_dropped(change, client, keys, &mut dropped));
        let ours = waiting.filter(|change| change.client == client);
        let backs = running.into_iter().chain(ours);
        let backs: Vec<_> = backs.filter_map(|change| change.back.as_ref()).collect();
        let moved: Vec<StoryKey> = backs.iter().flat_map(|back| back.keys()).collect();
        if backs.len() > 1 {
            text::last_changes(&unique(moved.iter()))
        } else {
            text::what_moved(&moved, &latest.place)
        }
    }

    /// Undoes the latest change of the client, also one that is not finished. The
    /// action names the one that the user saw.
    pub fn plan_undo(&mut self, asked: Asked, action: &Action) -> Result<Plan, Refusal> {
        if action.is_answered_undo() {
            // They must not go to another change than the one they are for.
            return Err(nothing_to_undo(text::NOTHING_TO_UNDO));
        }
        let latest = asked.client.and_then(|client| self.latest_of(client));
        if let Some(Latest::Unfinished(undo)) = &latest
            && undo.undoes.is_some()
        {
            let key = undo.keys.first().cloned();
            return Err(Refusal::Busy(key.unwrap_or(StoryKey(String::new()))));
        }
        if let Action::Undo { change: seen, .. } = action {
            let refused = match &latest {
                Some(latest) if latest.id() == *seen => None,
                Some(latest) if latest.id() > *seen => Some(text::newer_change(&latest.what())),
                // No change has this number, so nobody saw an offer.
                None if *seen == 0 => Some(text::NOTHING_TO_UNDO.into()),
                _ => Some(text::UNDO_GONE.into()),
            };
            if let Some(why) = refused {
                return Err(nothing_to_undo(&why));
            }
        }
        match latest {
            Some(Latest::Finished(undo)) => {
                let undo = undo.clone();
                self.start_undo(asked, &undo, action)
            }
            Some(Latest::Unfinished(change)) => {
                let keys = change.keys.clone();
                Ok(self.undo_unfinished(asked, &keys))
            }
            None => Err(nothing_to_undo(text::NOTHING_TO_UNDO)),
        }
    }

    pub fn start_undo(
        &mut self,
        asked: Asked,
        undo: &Undo,
        action: &Action,
    ) -> Result<Plan, Refusal> {
        let change = self.undo_change(asked, undo, action)?;
        Ok(if self.has_to_wait(&change.steps, 0) {
            Plan::Wait(change)
        } else {
            Plan::Start(change)
        })
    }

    /// The change that a question was about.
    pub fn undo_meant(
        &mut self,
        asked: Asked,
        meant: &Undo,
        action: &Action,
    ) -> Result<Plan, Refusal> {
        let list = asked.client.and_then(|client| self.undo.get(&client));
        if list.is_some_and(|list| list.iter().any(|undo| undo.id == meant.id)) {
            return self.start_undo(asked, meant, action);
        }
        let keys = meant.back.keys();
        let why = text::too_late_to_undo(&keys);
        Err(Refusal::No(Label::refused_undo(&keys), why))
    }

    /// The stories of each undo that has to wait until Jira's lists agree.
    pub fn putting_back(&self) -> Vec<StoryKey> {
        let waiting = self.changes.iter().filter(|change| change.waits_for_lists);
        waiting.flat_map(|change| change.keys.clone()).collect()
    }

    fn is_half_undone(&self, id: u64) -> bool {
        let change = self.changes.iter().find(|change| change.id == id);
        change.is_some_and(|change| {
            let is_rank = matches!(change.steps.front(), Some(Step::Rank { .. }));
            is_rank && change.undoes.is_some() && !change.done.is_empty()
        })
    }

    /// Jira surely didn't make the next step, which is sent once more later.
    /// `NotYet` only says to try again, which is no news about the story.
    fn put_back_later(&mut self, id: u64, failure: &Failure) {
        if let Some(change) = self.changes.iter_mut().find(|change| change.id == id) {
            change.progress = Progress::NotSent;
            change.waits_for_lists = true;
            change.turned_down = Some(failure.clone()).filter(Failure::is_changed);
        }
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
            change.client == client && change.back.is_some() && overlap(&change.keys, keys)
        });
        changes.max_by_key(|change| change.id)
    }

    /// `action` has the answers of the user, if Jira had a question.
    pub fn undo_change(
        &mut self,
        asked: Asked,
        undo: &Undo,
        action: &Action,
    ) -> Result<Change, Refusal> {
        let way = undo.back.way_back(&self.board).map_err(|why| {
            if let Some(client) = asked.client {
                self.forget_undo(client, undo.id);
            }
            Refusal::No(Label::refused_undo(&undo.back.keys()), why)
        })?;
        let change = Change {
            id: asked.id,
            client: asked.client,
            request: asked.request,
            label: Label::undo(&way.keys, &way.place),
            place: way.place,
            keys: way.keys,
            steps: way
                .steps
                .into_iter()
                .map(|step| answered(step, action))
                .collect(),
            done: Vec::new(),
            progress: Progress::NotSent,
            back: None,
            sent_from: None,
            expected: Vec::new(),
            refused: Vec::new(),
            waits_for_lists: false,
            turned_down: None,
            undoes: Some(undo.id),
        };
        self.admit_or_ask(change, asked, None, Some(undo))
    }
}

/// The step with what the user chose and filled in.
fn answered(step: Step, action: &Action) -> Step {
    match (step, action) {
        (Step::Move { key, from, to, .. }, Action::Undo { via, fields, .. }) => Step::Move {
            key,
            from,
            to,
            via: via.clone(),
            fields: fields.clone(),
        },
        (step, _) => step,
    }
}

/// Its steps are only known once the change that it undoes is done.
fn waiting_undo(asked: Asked, undone: &Change) -> Change {
    Change {
        id: asked.id,
        client: asked.client,
        request: asked.request,
        label: Label::refused_undo(&undone.keys),
        place: String::new(),
        keys: undone.keys.clone(),
        steps: VecDeque::new(),
        done: Vec::new(),
        progress: Progress::NotSent,
        back: None,
        sent_from: None,
        expected: Vec::new(),
        refused: Vec::new(),
        waits_for_lists: false,
        turned_down: None,
        undoes: Some(undone.id),
    }
}
