//! Saves the changes of stories again that the disk didn't take.
//!
//! A story can have two of them, and a form shows only one. So nobody could be sure
//! to save the other one by hand.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::sleep;
use uuid::Uuid;

use super::desk::EditEntry;
use super::{Account, Engine};

/// The next pause is twice as long, up to the longest one: a disk that hangs keeps
/// a thread for each try.
const FIRST: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(60);

impl Engine {
    /// Goes on until the disk has all of them. One is enough for all.
    pub(super) fn save_edits_again(&self) {
        let works = {
            let mut state = self.lock();
            if state.stop.is_on || state.edits.is_saving_again {
                return;
            }
            state.edits.is_saving_again = true;
            // What an older one still says is from before this failure.
            state.edits.disk_works = Arc::default();
            state.edits.disk_works.clone()
        };
        let engine = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = engine.until_edits_are_saved(&works) => {}
                () = engine.wait_for_stop() => {}
            }
        });
    }

    async fn until_edits_are_saved(&self, works: &Notify) {
        let mut pause = FIRST;
        loop {
            tokio::select! {
                () = sleep(pause) => {}
                () = works.notified() => {}
            }
            pause = LONGEST.min(pause * 2);
            let left = self.lock().edits.in_memory();
            for (id, account) in left {
                self.save_edit_again(&account, id).await;
            }
            let mut state = self.lock();
            if state.edits.in_memory().is_empty() {
                state.edits.is_saving_again = false;
                return;
            }
        }
    }

    async fn save_edit_again(&self, account: &Account, id: Uuid) {
        let turn = self.lock().edits.find(id, account).map(EditEntry::turn);
        // Whoever has the turn saves it, or says why not.
        let Some(_turn) = turn.and_then(|turn| turn.try_lock_owned().ok()) else {
            return;
        };
        let edit = {
            let state = self.lock();
            let entry = state.edits.find(id, account);
            entry
                .filter(|x| x.is_only_in_memory())
                .map(|x| x.edit.clone())
        };
        let Some(edit) = edit else {
            return;
        };
        if self.save_edit(&edit).await.is_ok() {
            self.change(|_| {});
        }
    }
}
