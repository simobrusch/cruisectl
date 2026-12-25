//! The edits of the user in memory.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use tokio::sync::Notify;
use uuid::Uuid;

use super::undo::EditUndo;
use super::{Account, Turn, words};
use crate::domain::{
    EditStage, IssueId, OpenStory, StoryInput, StoryKey, StoryValues, UnsavedEdit,
};
use crate::story_draft::{EditState, StoryEdit};

/// Nobody has more windows with old edits than that.
const MOST_GONE: usize = 50;

/// What the user agreed to after a question.
#[derive(Clone, Default)]
pub struct Agreed {
    /// What others wrote and the change may replace.
    pub replaces: StoryValues,
    /// The parts of the description that may go.
    pub drops: Vec<String>,
}

/// What one window was asked last, and what the user said yes to there.
#[derive(Default)]
struct Talk {
    asked: Agreed,
    agreed: Agreed,
}

/// Which window sent an edit, and the number of the change in the log.
#[derive(Clone, Copy)]
pub struct Sender {
    pub client: Uuid,
    pub number: u64,
}

/// Where the last words of an edit are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Words {
    OnDisk,
    /// They go with the engine.
    InMemory,
}

impl Words {
    pub fn after(save: &Result<(), String>) -> Self {
        if save.is_ok() {
            Self::OnDisk
        } else {
            Self::InMemory
        }
    }
}

/// One story that is edited.
pub struct EditEntry {
    pub edit: StoryEdit,
    /// Whether the request is on its way.
    pub is_sending: bool,
    /// Stays until it is known what became of the change.
    pub sender: Option<Sender>,
    /// Whether someone looks what Jira has of it.
    pub is_sought: bool,
    /// Whether a text for it was still in the user's editor when a window closed.
    pub has_left_text: bool,
    pub words: Words,
    /// By window: a yes is only about what that one has shown.
    talks: HashMap<Uuid, Talk>,
    turn: Turn,
}

impl EditEntry {
    pub fn new(edit: StoryEdit, words: Words) -> Self {
        Self {
            edit,
            is_sending: false,
            sender: None,
            is_sought: false,
            has_left_text: false,
            words,
            talks: HashMap::new(),
            turn: Turn::default(),
        }
    }

    pub fn turn(&self) -> Turn {
        self.turn.clone()
    }

    pub fn is_unclear(&self) -> bool {
        matches!(self.edit.state, EditState::Sent(_))
    }

    pub fn is_only_in_memory(&self) -> bool {
        self.words == Words::InMemory
    }

    /// Whether the disk has exactly these words. During a save, nobody knows.
    pub fn is_surely_on_disk(&self) -> bool {
        self.words == Words::OnDisk && (self.is_sending || self.turn.try_lock().is_ok())
    }

    /// Whether the user would miss it.
    fn counts(&self) -> bool {
        self.is_sending || self.has_left_text || self.edit.is_changed()
    }

    /// Whether the user only has to read what a change replaced.
    fn is_notice(&self) -> bool {
        self.edit.state == EditState::Saved
    }

    fn stage(&self) -> EditStage {
        match &self.edit.state {
            _ if self.is_sending => EditStage::Saving,
            EditState::Sent(_) => EditStage::Unclear,
            _ if self.edit.to_show.is_some() => EditStage::Replaced,
            _ => EditStage::Writing,
        }
    }

    /// The question that this window shows now.
    pub fn ask(&mut self, client: Uuid, about: Agreed) {
        self.talks.entry(client).or_default().asked = about;
    }

    /// What the user said yes to in this window so far. Without a yes, all of it is
    /// asked again.
    pub fn agreed(&mut self, client: Uuid, confirmed: bool) -> Agreed {
        let talk = self.talks.entry(client).or_default();
        let asked = std::mem::take(&mut talk.asked);
        if confirmed {
            talk.agreed.replaces.extend(asked.replaces);
            talk.agreed.drops.extend(asked.drops);
        } else {
            talk.agreed = Agreed::default();
        }
        talk.agreed.clone()
    }
}

/// An undo that is on its way.
pub struct Undoing {
    pub number: u64,
    /// The number of the change that it takes back. No other undo has it.
    pub change: u64,
    pub account: Account,
    pub key: StoryKey,
}

/// All edits, of all accounts.
#[derive(Default)]
pub struct Edits {
    pub open: Vec<EditEntry>,
    /// Edits that ended, for a window that still has one of them open.
    gone: Vec<StoryEdit>,
    /// What each window can undo, the newest last.
    pub undo: HashMap<Uuid, Vec<EditUndo>>,
    /// The undos that are on their way for a window. There can be several: one of
    /// another account, or one of a later edit.
    pub undoing: HashMap<Uuid, Vec<Undoing>>,
    /// Whether someone saves those again that the disk didn't take.
    pub is_saving_again: bool,
    /// Tells them that the disk took something.
    pub disk_works: Arc<Notify>,
}

impl Edits {
    pub fn find(&self, id: Uuid, account: &Account) -> Option<&EditEntry> {
        let mut open = self.open.iter();
        open.find(|entry| entry.edit.id == id && entry.edit.account == *account)
    }

    pub fn find_mut(&mut self, id: Uuid, account: &Account) -> Option<&mut EditEntry> {
        let mut open = self.open.iter_mut();
        open.find(|entry| entry.edit.id == id && entry.edit.account == *account)
    }

    /// The edit that has to show this, and its turn.
    pub fn with_notice(&self, account: &Account, notice: Uuid) -> Option<(Uuid, Turn)> {
        let mut open = self.open.iter();
        let entry = open.find(|entry| {
            let shown = entry.edit.to_show.as_ref();
            entry.edit.account == *account && shown.is_some_and(|shown| shown.id == notice)
        })?;
        Some((entry.edit.id, entry.turn()))
    }

    /// The edit with this ID, or the one that goes on with it.
    pub fn going_on(&mut self, id: Uuid, account: &Account) -> Option<&mut EditEntry> {
        let mut open = self.open.iter_mut();
        open.find(|entry| entry.edit.is_from(id) && entry.edit.account == *account)
    }

    pub fn remove(&mut self, id: Uuid) {
        let gone = self.open.extract_if(.., |entry| entry.edit.id == id);
        self.gone.extend(gone.map(|entry| entry.edit));
        let too_many = self.gone.len().saturating_sub(MOST_GONE);
        self.gone.drain(..too_many);
    }

    pub fn find_gone(&self, id: Uuid, account: &Account) -> Option<&StoryEdit> {
        let mut gone = self.gone.iter();
        gone.find(|edit| edit.id == id && edit.account == *account)
    }

    /// The story that had this key when somebody began to edit it.
    pub fn story_of(&self, key: &StoryKey, account: &Account) -> Option<IssueId> {
        let mut open = self.open.iter();
        let is_it = |entry: &&EditEntry| {
            entry.edit.story.key == *key && entry.edit.account == *account && entry.counts()
        };
        open.find(is_it).map(|entry| entry.edit.story.id.clone())
    }

    /// The edits of this account that the user would miss. The oldest one is first,
    /// but what was replaced comes before what is typed.
    fn missed(&self, account: &Account) -> impl Iterator<Item = &EditEntry> {
        let (notices, others): (Vec<_>, Vec<_>) = self
            .open
            .iter()
            .filter(|entry| entry.edit.account == *account && entry.counts())
            .partition(|entry| entry.is_notice());
        notices.into_iter().chain(others)
    }

    /// The first of them for this story.
    pub fn unsaved(&self, story: &IssueId, account: &Account) -> Option<&EditEntry> {
        self.missed(account)
            .find(|entry| entry.edit.story.id == *story)
    }

    /// Those of all accounts that the disk doesn't have.
    pub fn in_memory(&self) -> Vec<(Uuid, Account)> {
        let left = self.open.iter().filter(|entry| entry.is_only_in_memory());
        left.map(|entry| (entry.edit.id, entry.edit.account.clone()))
            .collect()
    }

    /// The edits to look for, because Jira's answer got lost.
    pub fn unclear(&self, account: &Account) -> Vec<Uuid> {
        let is_open = |entry: &&EditEntry| {
            let is_free = !entry.is_sending && !entry.is_sought;
            entry.is_unclear() && is_free && entry.edit.account == *account
        };
        let open = self.open.iter().filter(is_open);
        open.map(|entry| entry.edit.id).collect()
    }

    /// The changes that Jira doesn't have, one for each story.
    pub fn shown(&self, account: &Account) -> Vec<UnsavedEdit> {
        let mut seen = BTreeSet::new();
        let only_in_memory: BTreeSet<_> = self
            .missed(account)
            .filter(|entry| entry.is_only_in_memory())
            .map(|entry| &entry.edit.story.id.0)
            .collect();
        self.missed(account)
            .filter(|entry| seen.insert(entry.edit.story.id.0.clone()))
            .map(|entry| UnsavedEdit {
                story: entry.edit.story.id.clone(),
                key: entry.edit.story.key.clone(),
                title: entry.edit.input.title.clone(),
                stage: entry.stage(),
                is_on_disk: !only_in_memory.contains(&entry.edit.story.id.0),
            })
            .collect()
    }

    pub fn forget_client(&mut self, client: Uuid) {
        self.undo.remove(&client);
        self.undoing.remove(&client);
        for entry in &mut self.open {
            entry.talks.remove(&client);
            entry.sender = entry.sender.filter(|sender| sender.client != client);
        }
    }
}

/// The story as Jira has it now, with these fields of the edit from before: what
/// they had when the user began, and what the user made of them. So a change of
/// others in them is still noticed. This is a new edit: a window can still have the
/// old one open, and what it shows must be compared with the old base.
pub(super) fn rebased(before: &StoryEdit, story: OpenStory, fields: &[String]) -> StoryEdit {
    let fresh = story.input();
    let keep = |(base, input): (_, StoryInput), id: &String| {
        let base: crate::domain::Base = base;
        (
            base.with(id, &before.story.base),
            input.with(id, &before.input),
        )
    };
    let (base, input) = fields.iter().fold((story.base.clone(), fresh), keep);
    let was = before.was.iter().copied().chain([before.id]);
    StoryEdit {
        id: Uuid::new_v4(),
        was: was.collect(),
        version: Uuid::new_v4(),
        story: OpenStory { base, ..story },
        input,
        ..before.clone()
    }
}

/// An edit from before, with the story as Jira has it now. If there is no news, it
/// is still the same edit.
pub(super) fn merged(before: &StoryEdit, story: OpenStory) -> (StoryEdit, Vec<String>) {
    let changed: Vec<String> = before.story.differs(&before.input).into_keys().collect();
    let old = &before.story.base;
    let named = |ids: Vec<&String>| {
        let names = ids.into_iter().map(|id| words::field_name(&story, id));
        names.collect::<Vec<_>>()
    };
    let is_new = |id: &&String| story.base.get(id) != old.get(id);
    let names = named(changed.iter().filter(is_new).collect());
    let is_locked = |id: &&String| story.locked.contains_key(*id);
    let locked = named(changed.iter().filter(is_locked).collect());
    let notes = [
        (!changed.is_empty()).then(|| words::KEPT.to_string()),
        (!names.is_empty()).then(|| words::changed_since(&names)),
        (!locked.is_empty()).then(|| words::locked_since(&locked)),
    ];
    let notes = notes.into_iter().flatten().collect();
    let edit = rebased(before, story, &changed);
    if edit.story == before.story {
        return (before.clone(), notes);
    }
    (edit, notes)
}

/// Why it isn't in Jira.
pub(super) fn note_of(edit: &StoryEdit) -> Option<String> {
    match &edit.state {
        EditState::NotSaved(why) => Some(why.clone()),
        EditState::Writing | EditState::Sent(_) | EditState::Saved => None,
    }
}
