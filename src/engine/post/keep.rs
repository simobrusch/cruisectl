//! Saves what is typed on this computer.

use jiff::Timestamp;
use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use super::desk::PostEntry;
use super::{Account, Engine, GONE};
use crate::domain::{PostAnswer, TypedPost};
use crate::engine::state::State;
use crate::story_draft::{PostDraft, PostState};

const MOVED: &str = "This was changed in another window too, so what you typed is kept on its own \
                     now. Look at the story before you send it.";

const GONE_MEANWHILE: &str = "This was sent or thrown away in another window, so what you typed is \
                              kept on its own now. Look at the story before you send it.";
const NEW_ENGINE: &str = "The engine started anew since you opened this. If you may have sent it \
                          already, look at the story first.";

/// What a window typed, which is on disk.
pub(super) struct Kept {
    pub draft: PostDraft,
    /// Why it has another ID now, if it has.
    pub moved: Option<String>,
    /// Nobody else saves or sends it as long as this is there.
    pub _turn: Option<OwnedMutexGuard<()>>,
}

struct Taken {
    draft: PostDraft,
    moved: Option<String>,
    turn: Option<OwnedMutexGuard<()>>,
}

impl Engine {
    pub(super) async fn keep_post(&self, account: &Account, typed: &TypedPost) -> PostAnswer {
        match self.take_post(account, typed).await {
            Ok(kept) => PostAnswer::Kept {
                id: kept.draft.id,
                moved: kept.moved,
            },
            Err((id, why)) => PostAnswer::NotSent { id, why },
        }
    }

    /// Never writes over a text that this window hasn't seen, or that is on its
    /// way to Jira.
    pub(super) async fn take_post(
        &self,
        account: &Account,
        typed: &TypedPost,
    ) -> Result<Kept, (Uuid, String)> {
        let turn = self.lock().posts.turn(typed.id, account);
        let guard = match turn {
            Some(turn) => Some(turn.lock_owned().await),
            None => None,
        };
        let taken = self.lock().take_post(account, typed);
        let Some(Taken { draft, moved, turn }) = taken else {
            return Err((typed.id, GONE.into()));
        };
        let saved = self.save_post(&draft).await;
        self.change(|state| {
            if let Some(entry) = state.posts.find_mut(draft.id, account) {
                entry.is_on_disk = saved.is_ok();
            }
        });
        saved.map_err(|why| (draft.id, why))?;
        self.remove_post_texts(&typed.typing.edited).await;
        Ok(Kept {
            draft,
            moved,
            // The turn of a new one, which nobody else knows.
            _turn: turn.or(guard),
        })
    }
}

impl State {
    /// `None` if Jira has the same already, or the user threw the same away.
    fn take_post(&mut self, account: &Account, typed: &TypedPost) -> Option<Taken> {
        if let Some(entry) = self.posts.find_mut(typed.id, account) {
            let draft = &mut entry.draft;
            let is_same = draft.input == typed.input;
            let is_known = typed.typing.seen.contains(&draft.version);
            let is_sent = draft.state == PostState::Sent;
            if !is_same && (!is_known || is_sent) {
                let copy = with_text(draft, typed);
                let why = if is_sent { GONE_MEANWHILE } else { MOVED };
                return Some(self.add_post(copy, why));
            }
            // This is the only version that the window goes on with.
            draft.version = typed.typing.now;
            if !is_same {
                *draft = PostDraft {
                    id: draft.id,
                    mark: draft.mark,
                    sent: draft.sent.clone(),
                    ..with_text(draft, typed)
                };
            }
            entry.is_kept = true;
            return Some(Taken {
                draft: entry.draft.clone(),
                moved: None,
                turn: None,
            });
        }
        let (copy, why) = match self.posts.find_gone(typed.id, account) {
            Some(gone) if gone.input.says_the_same(&typed.input) => return None,
            Some(gone) => (with_text(gone, typed), GONE_MEANWHILE),
            None => (unknown(account, typed), NEW_ENGINE),
        };
        Some(self.add_post(copy, why))
    }

    fn add_post(&mut self, draft: PostDraft, why: &str) -> Taken {
        let mut entry = PostEntry::new(draft.clone());
        entry.is_kept = true;
        let turn = entry.turn().try_lock_owned().ok();
        self.posts.open.push(entry);
        Taken {
            draft,
            moved: Some(why.into()),
            turn,
        }
    }
}

/// One of its own with this text. Jira has never got it.
fn with_text(draft: &PostDraft, typed: &TypedPost) -> PostDraft {
    PostDraft {
        id: Uuid::new_v4(),
        mark: Uuid::new_v4(),
        input: typed.input.clone(),
        version: typed.typing.now,
        state: PostState::Writing,
        sent: None,
        ..draft.clone()
    }
}

fn unknown(account: &Account, typed: &TypedPost) -> PostDraft {
    PostDraft {
        id: typed.id,
        account: account.clone(),
        key: typed.key.clone(),
        kind: typed.kind.clone(),
        audience: None,
        opened: None,
        input: typed.input.clone(),
        version: typed.typing.now,
        mark: Uuid::new_v4(),
        state: PostState::Writing,
        sent: None,
        since: Timestamp::now(),
    }
}
