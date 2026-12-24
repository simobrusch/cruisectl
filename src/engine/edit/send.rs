//! The way of an edit to Jira: save, compare, write, look.

use uuid::Uuid;

use super::super::text::{Label, OFFLINE, STOPPING, not_logged, one_line};
use super::desk::Agreed;
use super::undo::EditUndo;
use super::words::{conflict_question, drops_question, label, replaced, saved_text};
use super::{Account, Engine, GONE, Typed};
use crate::domain::{Changed, ESTIMATE, SavedChange, StoryAnswer, StoryChange, StoryValues, TITLE};
use crate::engine::failure::Failure;
use crate::ports::PortError;
use crate::story_draft::{EditState, StoryEdit};

/// The most characters that Jira takes for a title.
const LONGEST_TITLE: usize = 255;
const NOTHING_NEW: &str = "Nothing was changed, so nothing was sent.";
const ASKED: &str = "Not sent: you have to decide something first.";
pub(super) const LOST: &str = "Jira's answer got lost, so it's unclear whether the change was saved. \
                               cruisectl looks for it, and your text stays here until then.";

impl Engine {
    /// Saves the change in Jira and returns once it has answered.
    pub(super) async fn send_edit(
        &self,
        client: Uuid,
        account: &Account,
        id: Uuid,
        typed: Typed<'_>,
        confirmed: bool,
    ) -> StoryAnswer {
        // Whatever happens next, the text is safe.
        let kept = match self.take_typed(account, id, typed).await {
            Ok(kept) => kept,
            Err((id, why)) => return StoryAnswer::NotSent { id, why },
        };
        let (edit, id) = (&kept.edit, kept.edit.id);
        let not_sent = |why: String| StoryAnswer::NotSent { id, why };
        if let Some(why) = kept.moved {
            return not_sent(why);
        }
        if let EditState::Sent(change) = &edit.state {
            return self.settle_edit(account, edit, change).await;
        }
        let (before, after) = edit.story.changes(&edit.input);
        if after.is_empty() {
            return match self.remove_edit(id).await {
                Ok(()) => StoryAnswer::Done(NOTHING_NEW.into()),
                Err(why) => not_sent(why),
            };
        }
        if let Some(why) = self.edit_objection(&after) {
            return not_sent(why);
        }
        let agreed = self.agreed(account, id, confirmed);
        let change = StoryChange {
            id: edit.story.id.clone(),
            key: edit.story.key.clone(),
            before,
            after,
            replaces: agreed.replaces,
            drops: agreed.drops,
            exact: false,
        };
        self.send_change(client, account, edit, change).await
    }

    fn edit_objection(&self, after: &StoryValues) -> Option<String> {
        if let Some(title) = after.get(TITLE).and_then(|title| title.as_str()) {
            if title.is_empty() {
                return Some("The story needs a title.".into());
            }
            if title.chars().count() > LONGEST_TITLE {
                let text = format!("Jira takes at most {LONGEST_TITLE} characters for a title.");
                return Some(text);
            }
        }
        let state = self.lock();
        match (state.stop.is_on, state.offline) {
            (true, _) => Some(STOPPING.into()),
            (_, true) => Some(OFFLINE.into()),
            _ => None,
        }
    }

    /// What the user said yes to so far. Without a yes, all of it is asked again.
    fn agreed(&self, account: &Account, id: Uuid, confirmed: bool) -> Agreed {
        let mut state = self.lock();
        let Some(entry) = state.edits.find_mut(id, account) else {
            return Agreed::default();
        };
        let asked = std::mem::take(&mut entry.asked);
        if confirmed {
            entry.agreed.replaces.extend(asked.replaces);
            entry.agreed.drops.extend(asked.drops);
        } else {
            entry.agreed = Agreed::default();
        }
        entry.agreed.clone()
    }

    /// The caller has the turn of the edit, which is on disk.
    async fn send_change(
        &self,
        client: Uuid,
        account: &Account,
        edit: &StoryEdit,
        change: StoryChange,
    ) -> StoryAnswer {
        let id = edit.id;
        let label = label(&edit.story, &change, false);
        let sent = EditState::Sent(Box::new(change.clone()));
        if let Err(why) = self.set_edit_state(account, id, sent).await {
            self.back_to_writing(account, id, EditState::Writing).await;
            return StoryAnswer::NotSent { id, why };
        }
        let log = {
            let mut state = self.lock();
            if let Some(entry) = state.edits.find_mut(id, account) {
                (entry.is_sending, entry.sender) = (true, Some(client));
            }
            let log = state.next_id();
            state.log_start(log, &label);
            state.recent.note([change.id.clone()]);
            self.publish(&mut state);
            log
        };
        let result = self.send_noted(account, log, &change).await;
        let answer = self
            .edit_answered(client, account, edit, &change, (log, &label), result)
            .await;
        self.change(|state| {
            if let Some(entry) = state.edits.find_mut(id, account) {
                (entry.is_sending, entry.sender) = (false, None);
            }
        });
        answer
    }

    /// Sends a change once its log entry is on disk.
    pub(super) async fn send_noted(
        &self,
        account: &Account,
        log: u64,
        change: &StoryChange,
    ) -> Result<Changed, PortError> {
        match self.note(log).await {
            Ok(()) => {}
            Err(Failure::NotLogged(why)) => return Err(PortError::NotSent(not_logged(&why))),
            Err(_) => return Err(PortError::NotSent(STOPPING.into())),
        }
        let change = change.clone();
        self.ask_jira(account, async move |jira| jira.edit_story(&change).await)
            .await
    }

    async fn edit_answered(
        &self,
        client: Uuid,
        account: &Account,
        edit: &StoryEdit,
        change: &StoryChange,
        (log, label): (u64, &Label),
        result: Result<Changed, PortError>,
    ) -> StoryAnswer {
        let id = edit.id;
        let end = |result: &str| self.change(|state| state.log_end(log, label, result));
        match result {
            Ok(Changed::Saved(saved)) => {
                self.edit_saved(client, edit, change, (log, label), *saved)
                    .await
            }
            Ok(Changed::Conflict(conflicts)) => {
                end(ASKED);
                let replaces = conflicts.iter().map(|x| (x.field.clone(), x.now.clone()));
                let asked = Agreed {
                    replaces: replaces.collect(),
                    drops: Vec::new(),
                };
                let text = conflict_question(&edit.story, change, &conflicts);
                self.ask_about_edit(account, id, asked, text).await
            }
            Ok(Changed::Drops(parts)) => {
                end(ASKED);
                let text = drops_question(&parts);
                let asked = Agreed {
                    replaces: StoryValues::new(),
                    drops: parts,
                };
                self.ask_about_edit(account, id, asked, text).await
            }
            Err(PortError::NoAnswer(_) | PortError::Other(_)) => {
                end(LOST);
                self.settle_edit(account, edit, change).await
            }
            Err(error) => {
                let why = error.to_string();
                end(&one_line(&why));
                self.back_to_writing(account, id, EditState::NotSaved(why.clone()))
                    .await;
                StoryAnswer::NotSent { id, why }
            }
        }
    }

    async fn ask_about_edit(
        &self,
        account: &Account,
        id: Uuid,
        asked: Agreed,
        question: String,
    ) -> StoryAnswer {
        self.back_to_writing(account, id, EditState::Writing).await;
        if let Some(entry) = self.lock().edits.find_mut(id, account) {
            entry.asked = asked;
        }
        StoryAnswer::NeedsConfirmation(question)
    }

    async fn edit_saved(
        &self,
        client: Uuid,
        edit: &StoryEdit,
        change: &StoryChange,
        (log, label): (u64, &Label),
        saved: SavedChange,
    ) -> StoryAnswer {
        let story = &edit.story;
        let text = saved_text(story, &saved, &label.done);
        let undo = EditUndo::of(change, &saved, story);
        self.change(|state| {
            state.log_end(log, label, &one_line(&text));
            state.recent.note([change.id.clone()]);
            state.show_edit(&change.key, &saved.now);
            state.can_undo_edit(client, log, undo);
        });
        self.sync_soon();
        if let Some((_, why)) = saved.refused.first() {
            let why = format!("Jira has the rest, but not the estimate: {why}");
            return self.keep_the_rest(edit, &saved, why).await;
        }
        if let Err(why) = self.remove_edit(edit.id).await {
            // At the next start, a look at the story tells that Jira has it.
            tracing::warn!("a saved edit stays on disk: {why}");
            self.change(|state| state.edits.remove(edit.id));
        }
        if saved.replaced.is_empty() {
            StoryAnswer::Done(text)
        } else {
            StoryAnswer::Replaced(replaced(story, &saved.replaced))
        }
    }

    /// Jira took everything but an estimate. What is left is a new edit: the base
    /// of one never changes.
    async fn keep_the_rest(
        &self,
        edit: &StoryEdit,
        saved: &SavedChange,
        why: String,
    ) -> StoryAnswer {
        let mut left = StoryEdit {
            id: Uuid::new_v4(),
            state: EditState::NotSaved(why.clone()),
            ..edit.clone()
        };
        let known = saved.now.iter().filter(|(field, _)| *field != ESTIMATE);
        let known = known.map(|(field, value)| (field.clone(), value.clone()));
        left.story.values.extend(known);
        left.story.text.clone_from(&edit.input.text);
        let id = left.id;
        let problem = self.replace_edit(edit, &left).await.err();
        let why = [Some(why), problem].into_iter().flatten();
        StoryAnswer::NotSent {
            id,
            why: why.collect::<Vec<_>>().join(" "),
        }
    }

    pub(super) async fn set_edit_state(
        &self,
        account: &Account,
        id: Uuid,
        to: EditState,
    ) -> Result<(), String> {
        let edit = {
            let mut state = self.lock();
            let entry = state.edits.find_mut(id, account).ok_or(GONE)?;
            entry.edit.state = to;
            entry.edit.clone()
        };
        self.save_edit(&edit).await
    }

    /// Jira surely doesn't have it, or not all of it.
    pub(super) async fn back_to_writing(&self, account: &Account, id: Uuid, to: EditState) {
        if let Err(why) = self.set_edit_state(account, id, to).await {
            // The disk still says that it was sent. Then the next start looks at
            // the story, which is safe.
            tracing::warn!("could not save the state of an edit: {why}");
        }
        self.change(|_| {});
    }

    /// The user need not wait for the board.
    pub(super) fn sync_soon(&self) {
        let engine = self.clone();
        tokio::spawn(async move { engine.check_jira().await });
    }
}
