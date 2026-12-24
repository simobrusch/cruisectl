//! Finds out what became of an edit whose answer got lost.

use std::time::Duration;

use serde_json::Value;
use tokio::time::sleep;
use uuid::Uuid;

use super::send::LOST;
use super::undo::EditUndo;
use super::words::{beside, has_change, held_back, label, names, replaced};
use super::{Account, Engine};
use crate::domain::{
    ESTIMATE, IssueId, Landed, Notice, OpenStory, StoryAnswer, StoryChange, StoryKey, StoryValues,
    TITLE,
};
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

    /// The caller has the turn of the edit. If the change replaced something, that
    /// stays with the edit until a window has shown it.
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
        let story = &edit.story;
        let label = label(story, change, false);
        let has_all = landed.missing.is_empty() && landed.other.is_empty();
        let text = if has_all {
            landed_text(story, &landed, &label.done)
        } else {
            why_not(story, &landed)
        };
        let held = story.held_back(&edit.input);
        let is_all = has_all && held.is_empty();
        let shown = replaced(story, &landed.replaced).map(|shown| {
            let text = if is_all {
                format!("{text}\nBut {shown}")
            } else {
                has_change(story, &shown)
            };
            Notice::new(text)
        });
        self.change(|state| {
            state.log_action(&label, &one_line(&text));
            if !landed.there.is_empty() {
                state.show_edit(&change.id, &landed.now);
                state.cannot_undo(account, id, &change.key);
            }
            if let Some(entry) = state.edits.find_mut(id, account) {
                entry.sender = None;
                entry.edit.to_show.clone_from(&shown);
                entry.edit.may_arrive |= landed.there.is_empty();
            }
        });
        if !landed.there.is_empty() {
            self.sync_soon();
        }
        if is_all {
            return self.all_landed(edit, text, shown).await;
        }
        let held = (!held.is_empty()).then(|| held_back(story, &held));
        let text = [Some(text), held].into_iter().flatten();
        let why = text.collect::<Vec<_>>().join(" ");
        self.back_to_writing(account, id, EditState::NotSaved(why.clone()))
            .await;
        match (shown, self.page_of(account, id)) {
            (Some(shown), Some(page)) => StoryAnswer::Partly {
                page: Box::new(page),
                replaced: Some(shown),
            },
            _ => StoryAnswer::NotSent { id, why },
        }
    }

    async fn all_landed(
        &self,
        edit: &StoryEdit,
        text: String,
        shown: Option<Notice>,
    ) -> StoryAnswer {
        if let Some(shown) = shown {
            return self.saved_but(edit, shown).await;
        }
        if let Err(why) = self.end_edit(edit).await {
            tracing::warn!("a saved edit stays on disk: {why}");
            self.change(|state| state.edits.remove(edit.id));
        }
        StoryAnswer::Done(text)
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

fn landed_text(story: &OpenStory, landed: &Landed, done: &str) -> String {
    let text = format!("{done} Jira's answer got lost, but the story has it.");
    text + &beside(story, &landed.replaced, landed.is_unchecked)
}

fn why_not(story: &OpenStory, landed: &Landed) -> String {
    let mut text = String::from("Jira's answer got lost.");
    for (ids, what) in [
        (&landed.there, "The story has your change of"),
        (&landed.missing, "It doesn't have your change of"),
        (&landed.other, "It has something else in"),
    ] {
        if !ids.is_empty() {
            text = format!("{text} {what}: {}.", names(story, ids));
        }
    }
    let is_unchecked = landed.is_unchecked && !landed.there.is_empty();
    text += &beside(story, &landed.replaced, is_unchecked);
    text + " Save again to send what is missing."
}

impl State {
    /// Shows the new title and points at once. The rest comes with the next sync.
    pub(super) fn show_edit(&mut self, id: &IssueId, now: &StoryValues) {
        let mut stories = self.board.stories.iter_mut();
        let Some(story) = stories.find(|story| story.id == *id) else {
            return;
        };
        if let Some(title) = now.get(TITLE).and_then(Value::as_str) {
            story.title = title.into();
        }
        if let Some(points) = now.get(ESTIMATE) {
            story.points = points.as_f64().and_then(|x| x.to_string().parse().ok());
        }
    }

    /// The story has a change of this window now that nobody can take back. An undo
    /// would take back an older one otherwise.
    fn cannot_undo(&mut self, account: &Account, id: Uuid, key: &StoryKey) {
        let sender = self.edits.find(id, account).and_then(|entry| entry.sender);
        if let Some(sender) = sender {
            let undo = EditUndo::impossible(account, key);
            self.can_undo_edit(sender.client, sender.number, undo);
        }
    }
}
