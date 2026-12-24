//! The list of the drafts that became stories, in memory and on disk. A list that
//! can't be read isn't an empty one: what is known stays, and the next sync tries
//! it again.

use super::Engine;
use super::desk::on_disk;
use crate::engine::trouble::Source;
use crate::story_draft::{DraftError, Finished};

impl Engine {
    /// The disk doesn't have all of the list.
    pub(super) fn show_unsaved_list(&self, why: &str) {
        tracing::warn!("the list of drafts that became stories isn't up to date");
        self.change(|state| {
            state.new_stories.is_behind = true;
            state.trouble.clear(Source::Finished);
            state.trouble.add(Source::Finished, [why.to_string()]);
        });
    }

    /// Brings memory and disk together if one of them lacks something. Forgets the
    /// notes that are too old to be compared with a new one.
    pub(in crate::engine) async fn settle_finished(&self) {
        let Some(desk) = self.desk() else {
            return;
        };
        let store = desk.store.clone();
        let now = store.now();
        let known = {
            let state = self.lock();
            let list = &state.new_stories;
            let has_old = list.finished.iter().any(|one| one.has_old_note(now));
            if !(list.is_unread || list.is_behind || has_old) {
                return;
            }
            list.finished.clone()
        };
        let merged = on_disk(move || store.merge_finished(&known)).await;
        let all = match merged {
            Ok(Ok(all)) => all,
            Ok(Err(error)) => return self.show_unsaved_list(&unsaved(&error)),
            Err(why) => return self.show_unsaved_list(&why),
        };
        self.change(|state| {
            let list = &mut state.new_stories;
            list.finished = Finished::merged(&list.finished, all.clone(), now);
            list.is_unread = false;
            // Something may have come meanwhile.
            list.is_behind = list.finished.iter().any(|one| !all.contains(one));
            state.trouble.clear(Source::Finished);
        });
    }
}

/// What the user hears about it.
pub(super) fn unsaved(error: &DraftError) -> String {
    match error {
        DraftError::Finished { .. } => error.to_string(),
        _ => format!("Could not save which drafts became stories. {error}"),
    }
}
