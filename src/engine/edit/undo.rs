//! Takes the last edit back, as long as the story still has it.

use std::cmp::Ordering;

use uuid::Uuid;

use super::desk::Undoing;
use super::words::{beside, field_name, label, replaced, saved_text};
use super::{Account, Engine};
use crate::domain::{
    Action, Changed, Conflict, Landed, Notice, OpenStory, Replaced, SavedChange, StoryChange,
    StoryKey, StoryValues,
};
use crate::engine::state::State;
use crate::engine::text::{self, Label, one_line};
use crate::ports::PortError;
use crate::protocol::{ActionOutcome, UndoOffer};

/// An edit is no action of a window, and those begin with 1.
const NO_ACTION: u64 = 0;

/// A finished edit.
#[derive(Clone)]
pub struct EditUndo {
    /// The number of the change. A higher one started later.
    id: u64,
    /// Who made the change. Nobody else may take it back.
    account: Account,
    key: StoryKey,
    /// `None` if nobody knows what to go back to.
    back: Option<Box<(StoryChange, OpenStory)>>,
}

impl EditUndo {
    pub(super) fn of(
        change: &StoryChange,
        saved: &SavedChange,
        (account, story): (&Account, &OpenStory),
    ) -> Self {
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
            mark: None,
        };
        // Whatever was replaced unseen would not come back.
        let is_known = saved.replaced.is_empty() && !saved.is_unchecked;
        Self {
            id: 0,
            account: account.clone(),
            key: change.key.clone(),
            back: is_known.then(|| Box::new((back, story.clone()))),
        }
    }

    pub(super) fn impossible(account: &Account, key: &StoryKey) -> Self {
        Self {
            id: 0,
            account: account.clone(),
            key: key.clone(),
            back: None,
        }
    }
}

/// What an undo is about, if it isn't about a move.
pub enum Latest {
    /// It is still on its way.
    Busy(StoryKey),
    /// It is an undo itself, and still on its way.
    Undoing(StoryKey),
    /// Its answer got lost, so an older one may not be the last.
    Unclear(StoryKey),
    Edit(EditUndo),
    /// The user saw the offer for an older change than this edit.
    Unseen(StoryKey),
}

impl Latest {
    /// Also if it can't be taken back now: then the undo says why, and an older
    /// change is never offered in its place.
    pub(in crate::engine) fn offer(&self, number: u64) -> Option<UndoOffer> {
        // Nobody can undo an undo.
        let is_undo = matches!(self, Self::Undoing(_));
        (!is_undo).then(|| UndoOffer {
            change: number,
            request: NO_ACTION,
            what: text::what_edited(self.key()),
        })
    }

    fn key(&self) -> &StoryKey {
        match self {
            Self::Busy(key) | Self::Undoing(key) | Self::Unclear(key) | Self::Unseen(key) => key,
            Self::Edit(undo) => &undo.key,
        }
    }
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

    /// What an undo of this window is about, if that is an edit. `None` if a move is
    /// newer, or if this is the answer to a question about one. The edit is taken
    /// off the list, so a second undo doesn't find it.
    pub(in crate::engine) fn edit_to_undo(
        &mut self,
        client: Uuid,
        action: &Action,
    ) -> Option<Latest> {
        let Action::Undo { change: seen, .. } = action else {
            return None;
        };
        if action.is_answered_undo() {
            return None;
        }
        let (number, latest) = self.latest_edit(client)?;
        if matches!(latest, Latest::Undoing(_)) {
            return Some(latest);
        }
        match number.cmp(seen) {
            Ordering::Equal => {}
            Ordering::Greater => return Some(Latest::Unseen(latest.key().clone())),
            // It is gone, and the undo of a move says so.
            Ordering::Less => return None,
        }
        if let Latest::Edit(undo) = &latest {
            self.forget_edit(client, undo.id);
            let running = Undoing {
                number: self.next_id(),
                change: undo.id,
                account: undo.account.clone(),
                key: undo.key.clone(),
            };
            self.edits.undoing.entry(client).or_default().push(running);
        }
        Some(latest)
    }

    /// The last thing that this window did in the account of now, with its number.
    /// `None` if that isn't an edit. An edit can outlive a change of the account,
    /// and the other account can have another story with the same key.
    pub(in crate::engine) fn latest_edit(&self, client: Uuid) -> Option<(u64, Latest)> {
        let account = &self.whose.account;
        let undoing = self.edits.undoing.get(&client).into_iter().flatten();
        let undoing = undoing.filter(|undoing| undoing.account == *account);
        let undoing = undoing.map(|undoing| (undoing.number, Latest::Undoing(undoing.key.clone())));
        let open = self.edits.open.iter();
        let open = open.filter(|entry| entry.edit.account == *account);
        let open = open.filter_map(|entry| {
            let sender = entry.sender.filter(|sender| sender.client == client)?;
            let key = entry.edit.story.key.clone();
            let latest = if entry.is_sending {
                Latest::Busy(key)
            } else {
                Latest::Unclear(key)
            };
            Some((sender.number, latest))
        });
        let mut done = self.edits.undo.get(&client).into_iter().flatten();
        let done = done.rfind(|undo| undo.account == *account);
        let done = done.map(|undo| (undo.id, Latest::Edit(undo.clone())));
        let all = open.chain(undoing).chain(done);
        let (number, latest) = all.max_by_key(|(number, _)| *number)?;
        let is_older = self.latest_move(client).is_some_and(|last| last > number);
        (!is_older).then_some((number, latest))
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
            Latest::Busy(key) | Latest::Undoing(key) => {
                return ActionOutcome::Busy(text::busy(&key));
            }
            Latest::Unseen(key) => {
                let what = text::what_edited(&key);
                return ActionOutcome::Failed(text::newer_change(&what));
            }
            Latest::Unclear(key) => return ActionOutcome::Failed(unclear(&key)),
            Latest::Edit(undo) => undo,
        };
        let outcome = self.take_back_edit(client, &undo).await;
        let mut state = self.lock();
        if let Some(undoing) = state.edits.undoing.get_mut(&client) {
            // Others can be on their way too.
            undoing.retain(|one| one.change != undo.id);
        }
        outcome
    }

    async fn take_back_edit(&self, client: Uuid, undo: &EditUndo) -> ActionOutcome {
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
        let log = {
            let mut state = self.lock();
            let log = state.next_id();
            state.log_start(log, &label);
            state.recent.note([change.id.clone()]);
            self.publish(&mut state);
            log
        };
        let account = &undo.account;
        let (change, result) = match self.marked(account, change.clone()).await {
            Ok(change) => {
                let sent = self.send_noted(account, log, &change).await;
                (change, sent)
            }
            Err(error) => (change.clone(), Err(error)),
        };
        let (outcome, next) = self.undone(account, story, &change, &label, result).await;
        if let ActionOutcome::Replaced { notice, .. } = &outcome {
            self.undone_but(account, story, notice.clone()).await;
        }
        let text = match &outcome {
            ActionOutcome::Done(text) | ActionOutcome::Failed(text) => one_line(text),
            ActionOutcome::Replaced { .. } => label.done.clone() + " It replaced something.",
            _ => String::new(),
        };
        self.change(|state| {
            state.log_end(log, &label, &text);
            state.recent.note([change.id.clone()]);
            // Another login must never send it.
            let next = match next {
                Next::Again => undo.clone(),
                Next::Unknown => EditUndo {
                    id: undo.id,
                    ..EditUndo::impossible(account, key)
                },
                Next::Older => return,
            };
            if state.whose.account == *account {
                let undos = state.edits.undo.entry(client).or_default();
                undos.push(next);
                undos.sort_by_key(|undo| undo.id);
            }
        });
        self.sync_soon();
        outcome
    }

    /// How it ended, and what the next undo is about.
    async fn undone(
        &self,
        account: &Account,
        story: &OpenStory,
        change: &StoryChange,
        label: &Label,
        result: Result<Changed, PortError>,
    ) -> (ActionOutcome, Next) {
        let failed = |why: String| ActionOutcome::Failed(why);
        match result {
            Ok(Changed::Saved(saved)) => {
                self.change(|state| state.show_edit(&change.id, &saved.now));
                let text = saved_text(story, &saved, &label.done);
                (told(story, change, text, &saved.replaced), Next::Older)
            }
            Ok(Changed::Conflict(conflicts)) => {
                let names = conflicts
                    .iter()
                    .map(|x: &Conflict| field_name(story, &x.field));
                let names = names.collect::<Vec<_>>().join(", ");
                let why = format!(
                    "Not undone: somebody changed {} since. This has another value now: {names}.",
                    change.key
                );
                (failed(why), Next::Older)
            }
            // A document that is put back lacks nothing.
            Ok(Changed::Drops(_)) => (failed(text::REPORT.into()), Next::Older),
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                let landed = self.landed(account, change).await;
                after_lost_undo(landed.as_ref(), (story, change), label)
            }
            Err(error) => (failed(format!("Not undone. {error}")), Next::Again),
        }
    }
}

/// What the next undo of a window is about.
enum Next {
    /// The same edit: it surely wasn't undone.
    Again,
    /// Nobody knows whether it was undone.
    Unknown,
    /// The change before it.
    Older,
}

/// The undo is made. What it replaced has to be shown.
fn told(story: &OpenStory, change: &StoryChange, text: String, all: &[Replaced]) -> ActionOutcome {
    match replaced(story, all) {
        None => ActionOutcome::Done(text),
        Some(shown) => ActionOutcome::Replaced {
            key: change.key.clone(),
            notice: Notice::new(format!(
                "Your last change of {} is undone. But {shown}",
                change.key
            )),
        },
    }
}

fn unclear(key: &StoryKey) -> String {
    format!(
        "Nothing was undone: it's unclear whether your last change of {key} was saved. \
         cruisectl looks for it."
    )
}

fn after_lost_undo(
    landed: Option<&Landed>,
    (story, change): (&OpenStory, &StoryChange),
    label: &Label,
) -> (ActionOutcome, Next) {
    let known = landed.filter(|landed| landed.other.is_empty());
    let known = known.map(|landed| (landed, landed.there.is_empty(), landed.missing.is_empty()));
    let failed = ActionOutcome::Failed;
    match known {
        Some((landed, _, true)) => {
            let beside = beside(story, &landed.replaced, landed.is_unchecked);
            let text = label.done.clone() + &beside;
            (told(story, change, text, &landed.replaced), Next::Older)
        }
        Some((_, true, false)) => {
            let why = "Not undone: Jira's answer got lost, and the story still has your change. \
                       Try again.";
            (failed(why.into()), Next::Again)
        }
        _ => {
            let why = format!(
                "Jira's answer got lost, so it's unclear whether {} was undone. Look at it.",
                change.key
            );
            (failed(why), Next::Unknown)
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
