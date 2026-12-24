//! The edits of the user in memory.

use std::collections::HashMap;

use uuid::Uuid;

use super::undo::EditUndo;
use super::{Account, Turn, words};
use crate::domain::{
    ESTIMATE, EditStage, OpenStory, StoryKey, StoryValues, TEXT, TITLE, UnsavedEdit,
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

/// One story that is edited.
pub struct EditEntry {
    pub edit: StoryEdit,
    /// Whether the request is on its way.
    pub is_sending: bool,
    /// The window that sent it.
    pub sender: Option<Uuid>,
    /// Whether someone looks what Jira has of it.
    pub is_sought: bool,
    /// What the last question was about, and what the user said yes to.
    pub asked: Agreed,
    pub agreed: Agreed,
    turn: Turn,
}

impl EditEntry {
    pub fn new(edit: StoryEdit) -> Self {
        Self {
            edit,
            is_sending: false,
            sender: None,
            is_sought: false,
            asked: Agreed::default(),
            agreed: Agreed::default(),
            turn: Turn::default(),
        }
    }

    pub fn turn(&self) -> Turn {
        self.turn.clone()
    }

    fn stage(&self) -> EditStage {
        match &self.edit.state {
            _ if self.is_sending => EditStage::Saving,
            EditState::Sent(_) => EditStage::Unclear,
            EditState::Writing | EditState::NotSaved(_) => EditStage::Writing,
        }
    }
}

/// All edits, of all accounts.
#[derive(Default)]
pub struct Edits {
    pub open: Vec<EditEntry>,
    /// Edits that ended, for a window that still has one of them open.
    gone: Vec<StoryEdit>,
    /// What each window can undo, the newest last.
    pub undo: HashMap<Uuid, Vec<EditUndo>>,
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

    pub fn is_sending(&self, id: Uuid) -> bool {
        let mut open = self.open.iter();
        open.any(|entry| entry.edit.id == id && entry.is_sending)
    }

    /// The oldest change of this story that Jira doesn't have.
    pub fn unsaved(&self, key: &StoryKey, account: &Account) -> Option<StoryEdit> {
        let is_it = |entry: &&EditEntry| {
            let edit = &entry.edit;
            edit.story.key == *key && edit.account == *account && edit.is_changed()
        };
        self.open.iter().find(is_it).map(|entry| entry.edit.clone())
    }

    /// The edits to look for, because Jira's answer got lost.
    pub fn unclear(&self, account: &Account) -> Vec<Uuid> {
        let is_open = |entry: &&EditEntry| {
            let is_unclear = matches!(entry.edit.state, EditState::Sent(_));
            is_unclear && !entry.is_sending && !entry.is_sought && entry.edit.account == *account
        };
        let open = self.open.iter().filter(is_open);
        open.map(|entry| entry.edit.id).collect()
    }

    /// The changes that Jira doesn't have, one for each story.
    pub fn shown(&self, account: &Account) -> Vec<UnsavedEdit> {
        let mine = self.open.iter().filter(|entry| {
            entry.edit.account == *account && (entry.is_sending || entry.edit.is_changed())
        });
        let mut shown: Vec<UnsavedEdit> = Vec::new();
        for entry in mine {
            let key = &entry.edit.story.key;
            if shown.iter().all(|other| other.key != *key) {
                shown.push(UnsavedEdit {
                    key: key.clone(),
                    stage: entry.stage(),
                });
            }
        }
        shown
    }
}

/// An edit from before, with the story as Jira has it now. The fields that the
/// user changed keep their old base, to notice what others do to them. If there
/// is any news, this is a new edit: a window can still have the old one open, and
/// what it shows must be compared with the old base.
pub(super) fn merged(before: &StoryEdit, story: OpenStory) -> (StoryEdit, Vec<String>) {
    let (old, after) = before.story.changes(&before.input);
    let mut names = Vec::new();
    let mut locked = Vec::new();
    let mut base = story;
    let mut input = base.input();
    for (id, was) in &old {
        if base.values.get(id) != Some(was) {
            names.push(base.name_of(id).to_string());
        }
        if base.locked.contains_key(id) {
            locked.push(base.name_of(id).to_string());
        }
        base.values.insert(id.clone(), was.clone());
        match id.as_str() {
            TEXT => {
                base.text.clone_from(&before.story.text);
                input.text.clone_from(&before.input.text);
            }
            TITLE => input.title.clone_from(&before.input.title),
            ESTIMATE => input.estimate = before.input.estimate,
            id => {
                input.fields.remove(id);
                let value = before.input.fields.get(id).cloned();
                input
                    .fields
                    .extend(value.map(|value| (id.to_string(), value)));
            }
        }
    }
    let notes = [
        (!after.is_empty()).then(|| words::KEPT.to_string()),
        (!names.is_empty()).then(|| words::changed_since(&names)),
        (!locked.is_empty()).then(|| words::locked_since(&locked)),
    ];
    if base == before.story {
        return (before.clone(), notes.into_iter().flatten().collect());
    }
    let edit = StoryEdit {
        id: Uuid::new_v4(),
        version: Uuid::new_v4(),
        story: base,
        input,
        ..before.clone()
    };
    (edit, notes.into_iter().flatten().collect())
}

/// Why it isn't in Jira.
pub(super) fn note_of(edit: &StoryEdit) -> Option<String> {
    match &edit.state {
        EditState::NotSaved(why) => Some(why.clone()),
        EditState::Writing | EditState::Sent(_) => None,
    }
}
