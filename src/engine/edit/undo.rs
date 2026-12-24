//! Takes the last edit back, as long as the story still has it.

use uuid::Uuid;

use super::words::{label, saved_text};
use super::{Account, Engine};
use crate::domain::{
    Action, Changed, Conflict, Landed, OpenStory, SavedChange, StoryChange, StoryKey, StoryValues,
};
use crate::engine::state::State;
use crate::engine::text::{self, Label, one_line};
use crate::ports::PortError;
use crate::protocol::ActionOutcome;

/// A finished edit.
#[derive(Clone)]
pub struct EditUndo {
    /// The number of the change. A higher one started later.
    id: u64,
    key: StoryKey,
    /// `None` if nobody knows what to go back to.
    back: Option<Box<(StoryChange, OpenStory)>>,
}

impl EditUndo {
    pub(super) fn of(change: &StoryChange, saved: &SavedChange, story: &OpenStory) -> Self {
        // What Jira had already is no change of ours.
        let ours = |values: &StoryValues, other: &StoryValues| {
            let changed = values
                .iter()
                .filter(|(id, value)| other.get(*id) != Some(value));
            changed
                .map(|(id, value)| (id.clone(), value.clone()))
                .collect::<StoryValues>()
        };
        let back = StoryChange {
            id: change.id.clone(),
            key: change.key.clone(),
            before: ours(&saved.now, &saved.before),
            after: ours(&saved.before, &saved.now),
            replaces: StoryValues::new(),
            drops: Vec::new(),
            exact: true,
        };
        // Whatever was replaced unseen would not come back.
        let is_known = saved.replaced.is_empty() && !saved.is_unchecked;
        Self {
            id: 0,
            key: change.key.clone(),
            back: is_known.then(|| Box::new((back, story.clone()))),
        }
    }

    pub(super) fn impossible(key: &StoryKey) -> Self {
        Self {
            id: 0,
            key: key.clone(),
            back: None,
        }
    }
}

/// What an undo is about, if it isn't about a move.
pub enum Latest {
    /// It is still on its way.
    Busy(StoryKey),
    Edit(EditUndo),
}

impl State {
    pub(super) fn can_undo_edit(&mut self, client: Uuid, id: u64, undo: EditUndo) {
        let is_nothing = undo
            .back
            .as_ref()
            .is_some_and(|back| back.0.after.is_empty());
        if !is_nothing {
            let undos = self.edits.undo.entry(client).or_default();
            undos.push(EditUndo { id, ..undo });
        }
    }

    /// The edit that an undo of this window takes back. `None` if a move is newer,
    /// or if this is the answer to a question about one.
    pub(in crate::engine) fn edit_to_undo(&self, client: Uuid, action: &Action) -> Option<Latest> {
        if *action != Action::undo() {
            return None;
        }
        let mut open = self.edits.open.iter();
        let sending = open.find(|entry| entry.is_sending && entry.sender == Some(client));
        if let Some(entry) = sending {
            return Some(Latest::Busy(entry.edit.story.key.clone()));
        }
        let edit = self.edits.undo.get(&client)?.last()?;
        let done = self.undo.get(&client).into_iter().flatten();
        let waiting = self.wishes.iter().map(|wish| &wish.change);
        let running = self.changes.iter().chain(waiting);
        let running = running.filter(|change| change.client == Some(client));
        let moves = done.map(|undo| undo.id).chain(running.map(|x| x.id));
        let is_newest = moves.max().is_none_or(|newest| newest < edit.id);
        is_newest.then(|| Latest::Edit(edit.clone()))
    }

    fn forget_edit(&mut self, client: Uuid, id: u64) {
        if let Some(undos) = self.edits.undo.get_mut(&client) {
            undos.retain(|undo| undo.id != id);
        }
    }
}

impl Engine {
    pub(in crate::engine) async fn undo_edit(&self, client: Uuid, latest: Latest) -> ActionOutcome {
        let undo = match latest {
            Latest::Busy(key) => return ActionOutcome::Busy(text::busy(&key)),
            Latest::Edit(undo) => undo,
        };
        // Once: two at the same time would both send it.
        self.lock().forget_edit(client, undo.id);
        let key = &undo.key;
        let Some(back) = &undo.back else {
            let why = format!(
                "Not undone: cruisectl doesn't know for sure what {key} had before your last \
                 change. Jira's history has it."
            );
            self.change(|state| state.log_action(&Label::refused_edit(key), &why));
            return ActionOutcome::Failed(why);
        };
        let (change, story) = (&back.0, &back.1);
        let label = label(story, change, true);
        let (account, log) = {
            let mut state = self.lock();
            let log = state.next_id();
            state.log_start(log, &label);
            state.recent.note([change.id.clone()]);
            self.publish(&mut state);
            (state.whose.account.clone(), log)
        };
        let result = self.send_noted(&account, log, change).await;
        let (outcome, may_try_again) = self.undone(&account, story, change, &label, result).await;
        let text = match &outcome {
            ActionOutcome::Done(text) | ActionOutcome::Failed(text) => one_line(text),
            _ => String::new(),
        };
        self.change(|state| {
            state.log_end(log, &label, &text);
            state.recent.note([change.id.clone()]);
            if may_try_again {
                let undos = state.edits.undo.entry(client).or_default();
                undos.push(undo.clone());
                undos.sort_by_key(|undo| undo.id);
            }
        });
        self.sync_soon();
        outcome
    }

    /// How it ended, and whether the same undo makes sense once more.
    async fn undone(
        &self,
        account: &Account,
        story: &OpenStory,
        change: &StoryChange,
        label: &Label,
        result: Result<Changed, PortError>,
    ) -> (ActionOutcome, bool) {
        let failed = |why: String| ActionOutcome::Failed(why);
        match result {
            Ok(Changed::Saved(saved)) => {
                self.change(|state| state.show_edit(&change.key, &saved.now));
                let text = saved_text(story, &saved, &label.done);
                (ActionOutcome::Done(text), false)
            }
            Ok(Changed::Conflict(conflicts)) => {
                let names = conflicts.iter().map(|x: &Conflict| story.name_of(&x.field));
                let names = names.collect::<Vec<_>>().join(", ");
                let why = format!(
                    "Not undone: somebody changed {} since. This has another value now: {names}.",
                    change.key
                );
                (failed(why), false)
            }
            // A document that is put back lacks nothing.
            Ok(Changed::Drops(_)) => (failed(text::REPORT.into()), false),
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                let landed = self.landed(account, change).await;
                after_lost_undo(landed.as_ref(), change, label)
            }
            Err(error) => (failed(format!("Not undone. {error}")), true),
        }
    }
}

fn after_lost_undo(
    landed: Option<&Landed>,
    change: &StoryChange,
    label: &Label,
) -> (ActionOutcome, bool) {
    let known = landed.filter(|landed| landed.other.is_empty());
    let known = known.map(|landed| (landed.there.is_empty(), landed.missing.is_empty()));
    let failed = ActionOutcome::Failed;
    match known {
        Some((_, true)) => (ActionOutcome::Done(label.done.clone()), false),
        Some((true, false)) => {
            let why = "Not undone: Jira's answer got lost, and the story still has your change. \
                       Try again.";
            (failed(why.into()), true)
        }
        _ => {
            let why = format!(
                "Jira's answer got lost, so it's unclear whether {} was undone. Look at it.",
                change.key
            );
            (failed(why), false)
        }
    }
}

impl Label {
    fn refused_edit(key: &StoryKey) -> Self {
        Self {
            what: "undo: edit".into(),
            target: Some(key.to_string()),
            done: String::new(),
        }
    }
}
