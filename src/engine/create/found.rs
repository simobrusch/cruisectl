//! Texts that were still in the user's editor when their window was closed.
//!
//! If the draft is still there, the user is asked when they open it. Else the
//! text becomes a draft of its own. Its file goes only once the text is safe.

use uuid::Uuid;

use super::claim::already;
use super::desk::{Entry, input, on_disk, with_input};
use super::{Account, Engine, Source, State};
use crate::domain::{FoundText, StoryInput};
use crate::story_draft::{Draft, DraftStage, LeftText, LeftTexts, Template};

/// What to do with such a text.
enum Next {
    /// It is in the draft, or in Jira.
    Remove,
    /// The user is asked once they open the draft.
    Wait,
    /// It is in this new draft, which has to be saved.
    Save(Uuid),
}

impl Engine {
    /// Finds a draft for each text that a closed window left.
    pub(in crate::engine) async fn gather_texts(&self) {
        let Some(desk) = self.desk() else {
            return;
        };
        // Two at once would make two drafts of one text.
        let _turn = desk.gathering.lock().await;
        let left = self.left_texts().await;
        let unreadable = left.unreadable.iter().map(|path| {
            let path = path.display();
            format!(
                "cruisectl couldn't take over what an editor saved for a story. It's in {path}."
            )
        });
        let mut problems: Vec<String> = unreadable.collect();
        let mut waits = false;
        for text in left.texts {
            let account = &text.about.account;
            let next = self.lock().next_for(&text);
            waits |= matches!(next, Next::Wait);
            let is_safe = match next {
                Next::Remove => true,
                Next::Wait => false,
                Next::Save(id) => match self.save_draft(account, id, Draft::clone).await {
                    Ok(_) => true,
                    Err((_, why)) => {
                        let text = "A text from your editor isn't saved as a draft yet:";
                        problems.push(format!("{text} {why}"));
                        false
                    }
                },
            };
            if is_safe {
                self.remove_texts(&[text.file]).await;
            }
        }
        self.name_problems(problems);
        if waits {
            // The story of an edit says it.
            self.change(|_| {});
        }
    }

    fn name_problems(&self, problems: Vec<String>) {
        if problems.is_empty() && !self.lock().trouble.is_in(Source::Editor) {
            return;
        }
        self.change(|state| {
            state.trouble.clear(Source::Editor);
            state.trouble.add(Source::Editor, problems);
        });
    }

    /// The first one for this draft.
    pub(super) async fn found_text(&self, draft: &Draft) -> Option<FoundText> {
        let is_it = |id| id == draft.id;
        self.found_in(is_it, &input(draft)).await
    }

    /// The same for the drafts or edits with these IDs and what was typed there.
    pub(in crate::engine) async fn found_in(
        &self,
        is_it: impl Fn(Uuid) -> bool,
        typed: &StoryInput,
    ) -> Option<FoundText> {
        let left = self.left_texts().await;
        let mut mine = left.texts.into_iter().filter(|x| is_it(x.about.draft));
        let found = mine.find(|x| x.about.text_in(typed).trim() != x.text.trim())?;
        Some(FoundText {
            file: found.file,
            field: found.about.field,
            text: found.text,
        })
    }

    /// What to ask before this draft goes, if the user can't know what is lost.
    pub(super) async fn loss(&self, draft: &Draft) -> Option<String> {
        let stage = match draft.stage {
            DraftStage::Sent => Some("Jira may have this story already."),
            DraftStage::Missing => Some("Jira doesn't show this story."),
            DraftStage::Writing | DraftStage::Refused(_) => None,
        };
        let waiting = self.found_text(draft).await.map(|found| {
            let start = found.start();
            format!("This text was still in your editor and goes with it:\n{start}")
        });
        let lines: Vec<String> = stage.map(String::from).into_iter().chain(waiting).collect();
        (!lines.is_empty()).then(|| format!("{}\nThrow it away?", lines.join("\n")))
    }

    /// The user doesn't want this draft any more.
    pub(in crate::engine) async fn drop_texts(&self, draft: Uuid) {
        let left = self.left_texts().await;
        let mine = left
            .texts
            .iter()
            .filter(|x| [x.about.draft, x.file].contains(&draft));
        let files: Vec<Uuid> = mine.map(|x| x.file).collect();
        self.remove_texts(&files).await;
    }

    /// These are part of a draft on disk now.
    pub(in crate::engine) async fn remove_texts(&self, files: &[Uuid]) {
        let Some(desk) = self.desk().filter(|_| !files.is_empty()) else {
            return;
        };
        let (store, files) = (desk.store.clone(), files.to_vec());
        let removed = on_disk(move || {
            for file in files {
                store.editing().remove(file);
            }
        });
        if let Err(why) = removed.await {
            tracing::warn!("could not remove the files of an editor: {why}");
        }
    }

    async fn left_texts(&self) -> LeftTexts {
        let Some(desk) = self.desk() else {
            return LeftTexts::default();
        };
        let store = desk.store.clone();
        let left = on_disk(move || store.editing().left()).await;
        left.unwrap_or_else(|why| {
            tracing::warn!("could not look for texts of an editor: {why}");
            LeftTexts::default()
        })
    }
}

impl State {
    fn next_for(&mut self, left: &LeftText) -> Next {
        let about = &left.about;
        let account: &Account = &about.account;
        let typed = about.with_text(&left.text);
        // The draft of this text has its ID, so there is never a second one.
        let mut finished = self.new_stories.finished.iter();
        if finished.any(|one| one.id == left.file) {
            return Next::Remove;
        }
        if let Some(entry) = self.new_stories.find(left.file, account.as_ref()) {
            let is_safe = entry.draft.is_on_disk();
            return if is_safe {
                Next::Remove
            } else {
                Next::Save(left.file)
            };
        }
        if let Some(entry) = self.edits.going_on(about.draft, account) {
            let is_there = about.text_in(&entry.edit.input).trim() == left.text.trim();
            entry.has_left_text |= !is_there;
            return if is_there { Next::Remove } else { Next::Wait };
        }
        let gone = self.edits.find_gone(about.draft, account);
        if gone.is_some_and(|edit| about.text_in(&edit.input).trim() == left.text.trim()) {
            return Next::Remove;
        }
        let entry = self.new_stories.find(about.draft, account.as_ref());
        if let Some(entry) = entry.filter(|entry| entry.is_kept || entry.is_sending) {
            let is_there = about.text_in(&input(&entry.draft)).trim() == left.text.trim();
            return if is_there { Next::Remove } else { Next::Wait };
        }
        let mut draft = Draft::new(&typed.project, &typed.kind, &Template::default());
        draft.account.clone_from(account);
        draft.id = left.file;
        let mut draft = with_input(&draft, &typed);
        let mut finished = self.new_stories.finished.iter();
        let finished = finished.find(|one| one.id == about.draft);
        if finished.is_some_and(|one| one.has_text_of(&draft)) {
            return Next::Remove;
        }
        let edited = about.edits.as_ref().map(|key| {
            format!(
                "This text was for {key}, but that change isn't here any more. Copy what you \
                 need, then throw this away."
            )
        });
        draft.doubt = finished.map(|one| already(&one.key)).or(edited);
        self.new_stories.open.push(Entry {
            is_kept: true,
            ..Entry::new(draft, None)
        });
        Next::Save(left.file)
    }
}
