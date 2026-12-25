//! Saves what is typed on this computer.

use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use super::desk::{EditEntry, Words};
use super::{Account, Engine, GONE, Typed};
use crate::domain::StoryAnswer;
use crate::engine::state::State;
use crate::story_draft::{EditState, StoryEdit};

const MOVED: &str = "This story was changed in another window too, so what you typed is a change of \
                     its own now.";

/// An edit with what a window typed, which is on disk.
pub(super) struct Kept {
    pub edit: StoryEdit,
    /// Why it is an edit of its own now, if it is.
    pub moved: Option<String>,
    /// Nobody else saves or sends it as long as this is there.
    pub _turn: Option<OwnedMutexGuard<()>>,
}

impl Engine {
    pub(super) async fn keep_edit(
        &self,
        account: &Account,
        id: Uuid,
        typed: Typed<'_>,
    ) -> StoryAnswer {
        match self.take_typed(account, id, typed).await {
            Ok(kept) => StoryAnswer::Kept {
                id: kept.edit.id,
                remarks: Vec::new(),
                moved: kept.moved,
            },
            Err((id, why)) => StoryAnswer::NotSent { id, why },
        }
    }

    /// Never writes over a text that this window hasn't seen, or that is on its
    /// way to Jira.
    pub(super) async fn take_typed(
        &self,
        account: &Account,
        id: Uuid,
        typed: Typed<'_>,
    ) -> Result<Kept, (Uuid, String)> {
        let turn = self.lock().edits.find(id, account).map(EditEntry::turn);
        let guard = match turn {
            Some(turn) => Some(turn.lock_owned().await),
            None => None,
        };
        let taken = self.lock().take_typed(account, id, typed);
        let taken = taken.ok_or_else(|| (id, GONE.to_string()))?;
        let Taken { edit, moved, turn } = taken;
        // The turn of a new edit, which nobody else knows.
        let turn = turn.or(guard);
        let saved = self.save_edit(&edit).await;
        {
            let mut state = self.lock();
            if !state.stop.is_on {
                self.publish_news(&mut state);
            }
        }
        saved.map_err(|why| (edit.id, why))?;
        self.remove_texts(&typed.typing.edited).await;
        Ok(Kept {
            edit,
            moved,
            _turn: turn,
        })
    }
}

struct Taken {
    edit: StoryEdit,
    moved: Option<String>,
    turn: Option<OwnedMutexGuard<()>>,
}

impl State {
    /// `None` if nobody knows any more what this window began with.
    fn take_typed(&mut self, account: &Account, id: Uuid, typed: Typed) -> Option<Taken> {
        let with_text = |edit: &StoryEdit| StoryEdit {
            input: typed.input.clone(),
            version: typed.typing.now,
            state: EditState::Writing,
            ..edit.clone()
        };
        let original = if let Some(entry) = self.edits.find_mut(id, account) {
            let edit = &entry.edit;
            let is_same = edit.input == *typed.input;
            let is_known = typed.typing.seen.contains(&edit.version);
            if !is_same && is_known && !matches!(edit.state, EditState::Sent(_)) {
                entry.edit = with_text(edit);
            } else if !is_same {
                let copy = with_text(edit);
                return Some(self.new_edit_of(copy));
            }
            if !typed.typing.edited.is_empty() {
                // The next look finds another one.
                entry.has_left_text = false;
            }
            // Without news, its state and its version stay.
            return Some(Taken {
                edit: entry.edit.clone(),
                moved: None,
                turn: None,
            });
        } else {
            self.edits.find_gone(id, account)?
        };
        // Jira has the same, or the user threw the same away.
        let is_news = original.input != *typed.input;
        let copy = is_news.then(|| with_text(original))?;
        Some(self.new_edit_of(copy))
    }

    fn new_edit_of(&mut self, copy: StoryEdit) -> Taken {
        let edit = StoryEdit {
            id: Uuid::new_v4(),
            was: Vec::new(),
            to_show: None,
            may_arrive: false,
            ..copy
        };
        let entry = EditEntry::new(edit.clone(), Words::InMemory);
        let turn = entry.turn().try_lock_owned().ok();
        self.edits.open.push(entry);
        Taken {
            edit,
            moved: Some(MOVED.into()),
            turn,
        }
    }
}
