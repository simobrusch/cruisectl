//! Finds out what became of an edit whose answer got lost.

use std::time::Duration;

use serde_json::Value;
use tokio::time::sleep;
use uuid::Uuid;

use super::send::LOST;
use super::undo::EditUndo;
use super::words::{label, names};
use super::{Account, Engine};
use crate::domain::{ESTIMATE, Landed, StoryAnswer, StoryChange, StoryKey, StoryValues, TITLE};
use crate::engine::state::State;
use crate::engine::text::one_line;
use crate::story_draft::{EditState, StoryEdit};

/// A request can still be on its way when its answer is given up. If the first
/// look finds nothing, there is another one after this.
const PAUSE: Duration = Duration::from_secs(3);

impl Engine {
    /// Jira answers. Looks for each edit whose answer got lost.
    pub(in crate::engine) fn seek_edits(&self) {
        let (ids, account) = {
            let mut state = self.lock();
            let account = state.whose.account.clone();
            let ids = state.edits.unclear(&account);
            for id in &ids {
                if let Some(entry) = state.edits.find_mut(*id, &account) {
                    entry.is_sought = true;
                }
            }
            (ids, account)
        };
        for id in ids {
            let (engine, account) = (self.clone(), account.clone());
            tokio::spawn(async move {
                tokio::select! {
                    () = engine.look_at_edit(&account, id) => {}
                    () = engine.wait_for_stop() => {}
                }
                if let Some(entry) = engine.lock().edits.find_mut(id, &account) {
                    entry.is_sought = false;
                }
            });
        }
    }

    /// Looks what Jira has of this edit, if that isn't known yet.
    pub(super) async fn look_at_edit(&self, account: &Account, id: Uuid) {
        let turn = self
            .lock()
            .edits
            .find(id, account)
            .map(super::desk::EditEntry::turn);
        let Some(turn) = turn else {
            return;
        };
        let _turn = turn.lock_owned().await;
        let edit = {
            let state = self.lock();
            state
                .edits
                .find(id, account)
                .map(|entry| entry.edit.clone())
        };
        if let Some(edit) = edit
            && let EditState::Sent(change) = &edit.state
        {
            self.settle_edit(account, &edit, change).await;
        }
    }

    /// The caller has the turn of the edit.
    pub(super) async fn settle_edit(
        &self,
        account: &Account,
        edit: &StoryEdit,
        change: &StoryChange,
    ) -> StoryAnswer {
        let id = edit.id;
        let Some(landed) = self.landed(account, change).await else {
            let why = LOST.into();
            return StoryAnswer::NotSent { id, why };
        };
        let (story, key) = (&edit.story, &change.key);
        let label = label(story, change, false);
        if landed.missing.is_empty() && landed.other.is_empty() {
            let text = format!(
                "{} Jira's answer got lost, but the story has it.",
                label.done
            );
            self.change(|state| {
                state.log_action(&label, &text);
                state.show_edit(key, &landed.now);
                // Another change would be taken back otherwise.
                let undo = EditUndo::impossible(key);
                if let Some(client) = state.edits.find(id, account).and_then(|x| x.sender) {
                    let number = state.next_id();
                    state.can_undo_edit(client, number, undo);
                }
            });
            if let Err(why) = self.remove_edit(id).await {
                tracing::warn!("a saved edit stays on disk: {why}");
                self.change(|state| state.edits.remove(id));
            }
            self.sync_soon();
            return StoryAnswer::Done(text);
        }
        let why = why_not(&landed, |ids| names(story, ids));
        self.change(|state| state.log_action(&label, &one_line(&why)));
        self.back_to_writing(account, id, EditState::NotSaved(why.clone()))
            .await;
        StoryAnswer::NotSent { id, why }
    }

    /// `None` if Jira can't tell now.
    pub(super) async fn landed(&self, account: &Account, change: &StoryChange) -> Option<Landed> {
        let look = || {
            let change = change.clone();
            self.ask_jira(account, async move |jira| jira.find_change(&change).await)
        };
        let first = look().await.ok()?;
        if first.missing.is_empty() {
            return Some(first);
        }
        tokio::select! {
            () = sleep(PAUSE) => look().await.ok(),
            () = self.wait_for_stop() => None,
        }
    }
}

fn why_not(landed: &Landed, names: impl Fn(&[String]) -> String) -> String {
    let mut text = String::from("Jira's answer got lost.");
    for (ids, what) in [
        (&landed.there, "The story has your change of"),
        (&landed.missing, "It doesn't have your change of"),
        (&landed.other, "It has something else in"),
    ] {
        if !ids.is_empty() {
            text = format!("{text} {what}: {}.", names(ids));
        }
    }
    text + " Save again to send what is missing."
}

impl State {
    /// Shows the new title and points at once. The rest comes with the next sync.
    pub(super) fn show_edit(&mut self, key: &StoryKey, now: &StoryValues) {
        let mut stories = self.board.stories.iter_mut();
        let Some(story) = stories.find(|story| story.key == *key) else {
            return;
        };
        if let Some(title) = now.get(TITLE).and_then(Value::as_str) {
            story.title = title.into();
        }
        if let Some(points) = now.get(ESTIMATE) {
            story.points = points.as_f64().and_then(|x| x.to_string().parse().ok());
        }
    }
}
