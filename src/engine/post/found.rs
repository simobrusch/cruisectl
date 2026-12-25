//! Comments that were still in the user's editor when their window was closed.

use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use super::Engine;
use super::desk::{PostEntry, Posts};
use crate::domain::{FoundText, PostInput};
use crate::engine::create::{Left, known, on_disk, remove_texts};
use crate::engine::trouble::Source;
use crate::story_draft::{EditedPost, EditorFiles, LeftText, LeftTexts, PostDraft, PostState};

/// What to do with such a text.
enum Next {
    /// The disk has it elsewhere, Jira has it, or the user wrote nothing.
    Remove,
    /// Its comment has other words, or isn't safe yet.
    Wait,
    /// This comment was made from it and has to be saved. Nobody else has its turn.
    Save(Box<PostDraft>, OwnedMutexGuard<()>),
}

impl Engine {
    /// Finds a place for each text that a closed window left. If its comment is
    /// still among the unsent ones, the user is asked when they open that.
    pub(in crate::engine) async fn gather_posts(&self) {
        if self.desk().is_none() {
            return;
        }
        let left = self.left_posts().await;
        let mut problems: Vec<String> = Vec::new();
        for path in &left.unreadable {
            problems.push(format!(
                "cruisectl couldn't take over what an editor saved for a comment. It's in {}.",
                path.display()
            ));
        }
        for text in left.texts {
            let next = self.lock().posts.next_for(&text);
            let is_safe = match next {
                Next::Remove => true,
                Next::Wait => false,
                Next::Save(draft, _turn) => {
                    self.save_found(&draft).await
                        && (has_text(&draft, &text) || self.post_began_with(&draft, &text))
                }
            };
            if is_safe {
                remove_texts(self.post_files(), &[known(&text)]).await;
            }
        }
        if !problems.is_empty() {
            self.change(|state| {
                state.trouble.clear(Source::PostEditor);
                state.trouble.add(Source::PostEditor, problems);
            });
        }
    }

    /// Returns whether it is on disk. The caller has its turn.
    async fn save_found(&self, draft: &PostDraft) -> bool {
        let is_saved = self.save_post(draft).await.is_ok();
        self.change(|state| {
            if let Some(entry) = state.posts.find_mut(draft.id, &draft.account) {
                entry.is_on_disk = is_saved;
            }
        });
        is_saved
    }

    /// The first one for this draft.
    pub(super) async fn found_post(&self, draft: &PostDraft) -> Option<FoundText> {
        let left = self.left_posts().await;
        let mut mine = left.texts.into_iter().filter(|x| is_for(x, draft));
        let found = mine.find(|x| !has_text(draft, x) && !self.post_began_with(draft, x))?;
        Some(FoundText {
            file: found.file,
            field: None,
            text: found.text,
        })
    }

    /// All that closed windows left for this draft.
    pub(super) async fn left_for_post(&self, draft: &PostDraft) -> Left<EditedPost> {
        let left = self.left_posts().await.texts.into_iter();
        let mine = left.filter(|x| is_for(x, draft));
        let (taken, waiting): (Vec<_>, Vec<_>) =
            mine.partition(|x| has_text(draft, x) || self.post_began_with(draft, x));
        Left::new(waiting, taken.iter().map(known).collect())
    }

    /// Whether the draft was made from exactly this text. The user has changed it
    /// since, so it is no news.
    fn post_began_with(&self, draft: &PostDraft, left: &LeftText<EditedPost>) -> bool {
        let state = self.lock();
        let entry = state.posts.find(draft.id, &draft.account);
        entry.is_some_and(|entry| entry.made_from == Some(known(left)))
    }

    /// The files of the editor with comments.
    pub(super) fn post_files(&self) -> Option<EditorFiles> {
        self.desk().map(|desk| desk.posts.editing().clone())
    }

    async fn left_posts(&self) -> LeftTexts<EditedPost> {
        let Some(desk) = self.desk() else {
            return LeftTexts::default();
        };
        let store = desk.posts.clone();
        let left = on_disk(move || store.editing().left_of()).await;
        left.unwrap_or_else(|why| {
            tracing::warn!("could not look for texts of an editor: {why}");
            LeftTexts::default()
        })
    }
}

/// A draft that was made from a text has the ID of its file. The editor can still
/// have saved more since.
fn is_for(left: &LeftText<EditedPost>, draft: &PostDraft) -> bool {
    left.about.draft == draft.id || left.file == draft.id
}

fn has_text(draft: &PostDraft, left: &LeftText<EditedPost>) -> bool {
    draft.input.text.trim() == left.text.trim()
}

impl Posts {
    fn next_for(&mut self, left: &LeftText<EditedPost>) -> Next {
        let about = &left.about;
        let account = &about.account;
        // The comment of this text has its ID, so there is never a second one.
        if let Some(entry) = self.find(left.file, account) {
            let is_there = has_text(&entry.draft, left) || entry.made_from == Some(known(left));
            return match entry.turn().try_lock_owned() {
                Ok(turn) if !entry.is_on_disk => Next::Save(Box::new(entry.draft.clone()), turn),
                Ok(_) if is_there => Next::Remove,
                Ok(_) | Err(_) => Next::Wait,
            };
        }
        let before = self.find(about.draft, account);
        if let Some(entry) = before.filter(|entry| entry.stays()) {
            let is_safe = has_text(&entry.draft, left) && entry.is_surely_on_disk();
            return if is_safe { Next::Remove } else { Next::Wait };
        }
        let input = PostInput {
            text: left.text.clone(),
            ..about.input.clone()
        };
        let is_untouched = before.is_some_and(|x| x.draft.input.says_the_same(&input));
        if is_untouched || input.is_empty() {
            return Next::Remove;
        }
        if self.has_gone([left.file, about.draft], account, (&input, known(left))) {
            return Next::Remove;
        }
        let before = before.map(|entry| &entry.draft);
        let before = before.or_else(|| self.find_gone(about.draft, account));
        let draft = PostDraft {
            id: left.file,
            account: account.clone(),
            key: about.key.clone(),
            kind: about.kind.clone(),
            // Only the one that was opened knows how it was in Jira.
            audience: before.and_then(|draft| draft.audience.clone()),
            knows_readers: before.is_some_and(|draft| draft.knows_readers),
            opened: before.and_then(|draft| draft.opened.clone()),
            input,
            version: Uuid::new_v4(),
            mark: Uuid::new_v4(),
            state: PostState::Writing,
            tries: Vec::new(),
            is_from_before: false,
            since: jiff::Timestamp::now(),
        };
        let mut entry = PostEntry::new(draft.clone());
        entry.is_kept = true;
        entry.made_from = Some(known(left));
        let turn = entry.turn().try_lock_owned();
        self.open.push(entry);
        match turn {
            Ok(turn) => Next::Save(Box::new(draft), turn),
            Err(_) => Next::Wait,
        }
    }
}
