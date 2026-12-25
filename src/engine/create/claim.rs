//! Which draft a window may write to and send.
//!
//! The engine gives out the ID of a draft. Several windows can have the same draft
//! open, also longer than it exists. Only a draft that is known and still has the
//! text that the window saw may be changed or sent. In all other cases the text
//! becomes a draft of its own, and the user hears why.

use std::sync::Arc;

use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

use super::desk::{Entry, with_input};
use super::{Account, Engine, State};
use crate::domain::{StoryInput, StoryKey, Typing};
use crate::story_draft::{Draft, DraftStage, Template};

const UNKNOWN: &str = "This story isn't known here any more. It may be in Jira already, so look at \
                       the board first. Your text is a draft now.";
const REPLACED: &str = "Another try with the same note took the place of this draft. Your text is a \
                        draft of its own now.";
pub(super) const STALE: &str = "Another window changed this story meanwhile. Its text stays as it \
                                is, and yours is a draft of its own now.";
const SENT: &str = "This story was sent to Jira meanwhile. What you typed is a draft of its own \
                    now.";

/// What a window sends.
#[derive(Clone, Copy)]
pub(in crate::engine) struct Typed<'a> {
    pub input: &'a StoryInput,
    pub typing: &'a Typing,
}

impl Typed<'_> {
    /// The draft with this text.
    pub fn in_draft(self, draft: &Draft) -> Draft {
        let mut typed = with_input(draft, self.input);
        let is_known = self.typing.seen.contains(&draft.version);
        // Without a difference, the other window goes on with it.
        if is_known || !typed.has_content_of(draft) {
            typed.version = self.typing.now;
        }
        typed
    }
}

/// The right to change a draft, as long as this lives.
pub(super) struct Claim {
    pub id: Uuid,
    /// Why this isn't the draft that the window named.
    pub moved: Option<String>,
    _turn: Option<OwnedMutexGuard<()>>,
}

pub(super) enum Claimed {
    Draft(Claim),
    /// Jira has all of this text already.
    Created(String),
}

impl Engine {
    /// Waits until nobody else saves or sends the draft.
    pub(super) async fn claim(&self, account: &Account, id: Uuid, typed: Typed<'_>) -> Claimed {
        loop {
            let turn = self.lock().story_turn(account, id, typed);
            let Some(turn) = turn else {
                break;
            };
            let guard = turn.clone().lock_owned().await;
            let mut state = self.lock();
            let entry = state.entry_of(account, id, typed);
            // It can have ended while this waited.
            if let Some(entry) = entry.filter(|entry| Arc::ptr_eq(&entry.turn, &turn)) {
                return match entry.claim(id, typed) {
                    Ok(moved) => Claimed::Draft(Claim {
                        id: entry.draft.id,
                        moved,
                        _turn: Some(guard),
                    }),
                    Err(why) => {
                        let original = entry.draft.clone();
                        state.make_copy(&original, id, typed, why)
                    }
                };
            }
        }
        self.lock().copy_of_gone(account, id, typed)
    }
}

impl Entry {
    /// Whether this window may change the draft. `Ok` has the reason if the
    /// window doesn't know yet that its text is here.
    fn claim(&self, id: Uuid, typed: Typed) -> Result<Option<String>, &'static str> {
        let has_same_text = with_input(&self.draft, typed.input).has_content_of(&self.draft);
        let is_known = typed.typing.seen.contains(&self.draft.version);
        if !has_same_text && !is_known {
            return Err(STALE);
        }
        if !has_same_text && self.draft.stage == DraftStage::Sent {
            return Err(SENT);
        }
        let why = || self.draft.doubt.clone().unwrap_or_else(|| UNKNOWN.into());
        Ok((self.draft.id != id).then(why))
    }
}

impl State {
    /// The draft with this ID, or the one that got the text of this window since.
    fn entry_of(&mut self, account: &Account, id: Uuid, typed: Typed) -> Option<&mut Entry> {
        let entries = &mut self.new_stories.open;
        let is_mine = |entry: &Entry| entry.draft.account == *account;
        let at = entries
            .iter()
            .position(|entry| is_mine(entry) && entry.draft.id == id);
        let has_my_text =
            |entry: &Entry| is_mine(entry) && typed.typing.seen.contains(&entry.draft.version);
        let at = at.or_else(|| entries.iter().position(has_my_text))?;
        entries.get_mut(at)
    }

    fn story_turn(&mut self, account: &Account, id: Uuid, typed: Typed) -> Option<Arc<Mutex<()>>> {
        let entry = self.entry_of(account, id, typed)?;
        Some(entry.turn.clone())
    }

    /// The text of a window whose draft isn't here any more.
    fn copy_of_gone(&mut self, account: &Account, id: Uuid, typed: Typed) -> Claimed {
        let mut replaced = self.new_stories.replaced.iter();
        let replaced = replaced.find(|draft| draft.id == id && draft.account == *account);
        // It keeps its note, to be compared with the other try, and it's the
        // user's now.
        if let Some(draft) = replaced.map(|draft| draft.left_by_ai(None)) {
            return self.make_copy(&draft, id, typed, REPLACED);
        }
        let mut draft = Draft::new("", "", &Template::default());
        draft.account.clone_from(account);
        self.make_copy(&draft, id, typed, UNKNOWN)
    }

    /// Makes the text a draft of its own. The caller saves it.
    fn make_copy(&mut self, original: &Draft, id: Uuid, typed: Typed, why: &str) -> Claimed {
        let text = with_input(original, typed.input);
        let mut finished = self.new_stories.finished.iter();
        let finished = finished.find(|one| one.id == id);
        let why = match finished {
            Some(one) if one.has_text_of(&text) => return Claimed::Created(already(&one.key)),
            Some(one) => format!(
                "{} What you typed since is a draft of its own now.",
                already(&one.key)
            ),
            None => why.into(),
        };
        let turn = Arc::new(Mutex::new(()));
        // Nobody else knows it.
        let guard = turn.clone().try_lock_owned().ok();
        let mut draft = text.copy();
        draft.version = typed.typing.now;
        draft.doubt = Some(why.clone());
        let id = draft.id;
        self.new_stories.open.push(Entry {
            is_kept: true,
            turn,
            ..Entry::new(draft, None)
        });
        Claimed::Draft(Claim {
            id,
            moved: Some(why),
            _turn: guard,
        })
    }
}

pub(super) fn already(key: &StoryKey) -> String {
    format!("{key} was created from this story already.")
}
