//! Comments that were still in the user's editor when their window was closed.

use uuid::Uuid;

use super::desk::PostEntry;
use super::{Account, Engine};
use crate::domain::FoundText;
use crate::engine::create::{Left, on_disk};
use crate::engine::trouble::Source;
use crate::story_draft::{EditedPost, LeftText, LeftTexts, PostDraft, PostState};

impl Engine {
    /// Finds a place for each text that a closed window left. If its comment is
    /// still here, the user is asked when they open that.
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
            let account = text.about.account.clone();
            let known = self.lock().posts.draft(text.about.draft, &account);
            let is_safe = match known {
                Some(draft) => draft.input.text.trim() == text.text.trim(),
                None => self.adopt(&account, &text).await,
            };
            if is_safe {
                self.remove_post_texts(&[text.file]).await;
            }
        }
        if !problems.is_empty() {
            self.change(|state| {
                state.trouble.clear(Source::PostEditor);
                state.trouble.add(Source::PostEditor, problems);
            });
        }
    }

    /// Makes the text a draft with the ID of its file, so there is never a second
    /// one. Returns whether it is on disk.
    async fn adopt(&self, account: &Account, left: &LeftText<EditedPost>) -> bool {
        let known = self
            .lock()
            .posts
            .find(left.file, account)
            .map(|entry| (entry.draft.clone(), entry.is_on_disk));
        let draft = match known {
            Some((_, true)) => return true,
            Some((draft, false)) => draft,
            None => {
                let gone = self
                    .lock()
                    .posts
                    .find_gone(left.about.draft, account)
                    .cloned();
                let mut input = left.about.input.clone();
                input.text.clone_from(&left.text);
                // Jira has it, or the user threw the same away.
                if gone.is_some_and(|gone| gone.input.says_the_same(&input)) {
                    return true;
                }
                let draft = PostDraft {
                    id: left.file,
                    account: account.clone(),
                    key: left.about.key.clone(),
                    kind: left.about.kind.clone(),
                    audience: None,
                    knows_readers: false,
                    opened: None,
                    input,
                    version: Uuid::new_v4(),
                    mark: Uuid::new_v4(),
                    state: PostState::Writing,
                    tries: Vec::new(),
                    is_from_before: false,
                    since: jiff::Timestamp::now(),
                };
                let mut entry = PostEntry::kept(draft.clone());
                entry.is_on_disk = false;
                self.lock().posts.open.push(entry);
                draft
            }
        };
        let is_saved = self.save_post(&draft).await.is_ok();
        self.change(|state| {
            if let Some(entry) = state.posts.find_mut(draft.id, account) {
                entry.is_on_disk = is_saved;
            }
        });
        is_saved
    }

    /// The first one for this draft.
    pub(super) async fn found_post(&self, draft: &PostDraft) -> Option<FoundText> {
        let left = self.left_posts().await;
        let mut mine = left.texts.into_iter();
        let found =
            mine.find(|x| x.about.draft == draft.id && x.text.trim() != draft.input.text.trim())?;
        Some(FoundText {
            file: found.file,
            field: None,
            text: found.text,
        })
    }

    /// All that closed windows left for this draft.
    pub(super) async fn left_for_post(&self, draft: &PostDraft) -> Left<EditedPost> {
        let left = self.left_posts().await.texts.into_iter();
        // Such a draft was made from the text, and has its ID.
        let mine = left.filter(|x| x.about.draft == draft.id || x.file == draft.id);
        let has_it = |x: &LeftText<EditedPost>| {
            x.file == draft.id || x.text.trim() == draft.input.text.trim()
        };
        let (taken, waiting): (Vec<_>, Vec<_>) = mine.partition(has_it);
        Left::new(waiting, taken.iter().map(|x| x.file).collect())
    }

    /// These are part of a draft on disk now.
    pub(super) async fn remove_post_texts(&self, files: &[Uuid]) {
        let Some(desk) = self.desk().filter(|_| !files.is_empty()) else {
            return;
        };
        let (store, files) = (desk.posts.clone(), files.to_vec());
        let removed = on_disk(move || {
            for file in files {
                store.editing().remove(file);
            }
        });
        if let Err(why) = removed.await {
            tracing::warn!("could not remove the files of an editor: {why}");
        }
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
