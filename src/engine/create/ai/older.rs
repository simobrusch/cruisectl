//! What earlier tries with the same note left. The new try has all of it, so the
//! user would only find the same draft several times.

use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use super::{Account, Engine};
use crate::domain::KnownText;
use crate::engine::create::found::unclear;
use crate::engine::state::State;
use crate::story_draft::Draft;

pub(super) struct Older {
    pub draft: Draft,
    is_kept: bool,
    /// Files of the editor whose text the draft has.
    texts: Vec<KnownText>,
    /// Nobody changes or sends it meanwhile.
    _turn: OwnedMutexGuard<()>,
}

impl Engine {
    /// Nobody needs these once the draft with this ID is on disk. Drafts that the
    /// user has changed aren't among them, and neither are those that somebody
    /// works on. `has_answer` is whether an AI has answered for this draft: before
    /// that, the answers of earlier tries stay.
    pub(super) async fn older_tries(
        &self,
        account: &Account,
        id: Uuid,
        has_answer: bool,
    ) -> Vec<Older> {
        let found = self.lock().older_tries(account, id, has_answer);
        let mut older = Vec::new();
        for one in found {
            // The user may have typed in an editor that isn't closed yet.
            let left = self.left_for_draft(&one.draft).await;
            if left.is_nothing() && unclear(&one.draft).is_none() {
                let texts = left.all();
                older.push(Older { texts, ..one });
            }
        }
        older
    }

    /// The draft that takes their place has to be on disk.
    pub(super) async fn drop_tries(&self, older: Vec<Older>) {
        for one in older {
            let id = one.draft.id;
            let draft = one.is_kept.then(|| one.draft.clone());
            // First, as a window can ask for it at any time.
            self.lock().new_stories.replaced.push(one.draft);
            let removed = self.remove_draft(id, draft, &one.texts).await;
            if removed.is_err() {
                tracing::warn!("could not remove the draft of an earlier try");
            }
            if removed != Ok(true) {
                self.lock()
                    .new_stories
                    .replaced
                    .retain(|draft| draft.id != id);
            }
        }
    }
}

impl State {
    fn older_tries(&mut self, account: &Account, id: Uuid, has_answer: bool) -> Vec<Older> {
        let new = self.new_stories.find(id, account.as_ref());
        let Some(new) = new.map(|entry| entry.draft.clone()) else {
            return Vec::new();
        };
        let open = self.new_stories.open.iter();
        let idle = open.filter(|entry| entry.ai.is_none() && !entry.is_sending);
        let idle = idle.filter(|entry| entry.late.is_none());
        let older = idle.filter(|entry| entry.draft.is_older_try_of(&new, has_answer));
        let older = older.filter_map(|entry| {
            Some(Older {
                draft: entry.draft.clone(),
                is_kept: entry.is_kept,
                texts: Vec::new(),
                _turn: entry.turn.clone().try_lock_owned().ok()?,
            })
        });
        older.collect()
    }
}
