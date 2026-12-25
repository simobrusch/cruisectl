//! Texts that were still in the user's editor when their window was closed.
//!
//! If the draft is still there, the user is asked when they open it. Else the
//! text becomes a draft of its own. Its file goes only once the text is safe.

use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

use super::claim::already;
use super::desk::{Entry, input, on_disk, with_input};
use super::{Account, Engine, Source, State};
use crate::domain::{DraftDoubt, FoundText, KnownDraft, KnownText, StoryInput, named, start_of};
use crate::engine::text::one_line;
use crate::story_draft::{
    Aside, Draft, DraftStage, EditedText, EditorFiles, LeftText, LeftTexts, Template,
};

/// What closed windows left for one draft or edit.
pub(in crate::engine) struct Left<A = EditedText> {
    /// The draft doesn't have these. The oldest one first.
    waiting: Vec<LeftText<A>>,
    /// Those that it has.
    taken: Vec<KnownText>,
}

impl<A> Left<A> {
    pub fn new(waiting: Vec<LeftText<A>>, taken: Vec<KnownText>) -> Self {
        Self { waiting, taken }
    }

    pub fn is_nothing(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Whether the user knows all that would be lost.
    pub fn is_known(&self, named: &[KnownText]) -> bool {
        self.lost().iter().all(|text| named.contains(text))
    }

    /// Those that would be lost.
    pub fn lost(&self) -> Vec<KnownText> {
        self.waiting.iter().map(known).collect()
    }

    pub fn all(&self) -> Vec<KnownText> {
        let waiting = self.waiting.iter().map(known);
        waiting.chain(self.taken.iter().copied()).collect()
    }

    /// Names each text that would be lost.
    pub fn told(&self, name: impl Fn(&A) -> String) -> Option<String> {
        let start = match self.waiting.len() {
            0 => return None,
            1 => "This text was still in your editor and goes with it:",
            _ => "These texts were still in your editor and go with it:",
        };
        let texts = self.waiting.iter().map(|text| {
            let name = name(&text.about);
            format!("{name}:\n{}", start_of(&text.text))
        });
        let lines: Vec<String> = [start.into()].into_iter().chain(texts).collect();
        Some(lines.join("\n"))
    }
}

impl Left {
    /// The one to offer.
    fn first(self) -> Option<FoundText> {
        let found = self.waiting.into_iter().next()?;
        Some(FoundText {
            file: found.file,
            field: found.about.field,
            text: found.text,
        })
    }
}

/// What to do with such a text.
enum Next {
    /// The disk has it in the draft, Jira has it, or the user wrote nothing.
    Remove,
    /// The user is asked once they open the draft, or it isn't safe yet.
    Wait,
    /// This draft was made from it and has to be saved. Nobody else has its turn.
    Save(Uuid, OwnedMutexGuard<()>),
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
                Next::Save(id, _turn) => match self.save_draft(account, id, Draft::clone).await {
                    Ok((draft, _)) => {
                        has_text(&draft, &text) || self.began_with(&draft) == Some(known(&text))
                    }
                    Err((_, why)) => {
                        let text = "A text from your editor isn't saved as a draft yet:";
                        problems.push(format!("{text} {why}"));
                        false
                    }
                },
            };
            if is_safe {
                self.remove_texts(&[known(&text)]).await;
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
        self.left_for_draft(draft).await.first()
    }

    /// The text of the editor that this draft began with, if that is known.
    fn began_with(&self, draft: &Draft) -> Option<KnownText> {
        let mut state = self.lock();
        let entry = state.new_stories.find(draft.id, draft.account.as_ref())?;
        entry.made_from
    }

    /// The same for the edits with these IDs and what was typed there.
    pub(in crate::engine) async fn found_in(
        &self,
        is_it: impl Fn(Uuid) -> bool,
        typed: &StoryInput,
    ) -> Option<FoundText> {
        self.left_for(is_it, typed).await.first()
    }

    /// All that was left for the drafts or edits with these IDs.
    pub(in crate::engine) async fn left_for(
        &self,
        is_it: impl Fn(Uuid) -> bool,
        typed: &StoryInput,
    ) -> Left {
        let mut left = Left {
            waiting: Vec::new(),
            taken: Vec::new(),
        };
        for text in self.left_texts().await.texts {
            // A draft that was made from a text has the ID of its file. The editor can
            // still have saved more since.
            if !is_it(text.file) && !is_it(text.about.draft) {
                continue;
            }
            if text.about.text_in(typed).trim() == text.text.trim() {
                left.taken.push(known(&text));
            } else {
                left.waiting.push(text);
            }
        }
        left
    }

    pub(super) async fn left_for_draft(&self, draft: &Draft) -> Left {
        let made_from = self.began_with(draft);
        let is_it = |id| id == draft.id || made_from.is_some_and(|text| text.file == id);
        let mut left = self.left_for(is_it, &input(draft)).await;
        // The user has changed it since, so it is no news.
        let is_old = |text: &mut LeftText<EditedText>| made_from == Some(known(text));
        let old = left.waiting.extract_if(.., is_old);
        left.taken.extend(old.map(|text| known(&text)));
        left
    }

    /// Takes these away until [`Self::end_aside`], as long as they are still as they
    /// were read. `None` if one isn't: then nothing may be thrown away.
    pub(in crate::engine) async fn set_aside(
        &self,
        texts: Vec<KnownText>,
    ) -> Result<Option<Vec<Aside>>, String> {
        set_aside(self.story_files(), texts).await
    }

    /// `is_over` if nobody needs them any more. Else they are where they were.
    pub(in crate::engine) async fn end_aside(&self, aside: Vec<Aside>, is_over: bool) {
        end_aside(self.story_files(), aside, is_over).await;
    }

    /// These are part of a draft on disk now.
    pub(in crate::engine) async fn remove_texts(&self, texts: &[KnownText]) {
        remove_texts(self.story_files(), texts).await;
    }

    fn story_files(&self) -> Option<EditorFiles> {
        self.desk().map(|desk| desk.store.editing().clone())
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

/// See [`Engine::set_aside`]. Without files, there is nothing to take away.
pub(in crate::engine) async fn set_aside(
    files: Option<EditorFiles>,
    texts: Vec<KnownText>,
) -> Result<Option<Vec<Aside>>, String> {
    let Some(files) = files.filter(|_| !texts.is_empty()) else {
        return Ok(Some(Vec::new()));
    };
    let aside = on_disk(move || files.set_aside(&texts)).await?;
    aside.map_err(|error| format!("The files of your editor can't be moved: {}.", error.kind()))
}

/// See [`Engine::end_aside`].
pub(in crate::engine) async fn end_aside(
    files: Option<EditorFiles>,
    aside: Vec<Aside>,
    is_over: bool,
) {
    let Some(files) = files.filter(|_| !aside.is_empty()) else {
        return;
    };
    let ended = on_disk(move || {
        if is_over {
            files.discard(aside);
        } else {
            files.put_back(aside);
        }
    });
    if let Err(why) = ended.await {
        tracing::warn!("could not end with the files of an editor: {why}");
    }
}

/// These are safe elsewhere. One that was saved again since stays.
pub(in crate::engine) async fn remove_texts(files: Option<EditorFiles>, texts: &[KnownText]) {
    let Some(files) = files.filter(|_| !texts.is_empty()) else {
        return;
    };
    let texts = texts.to_vec();
    let removed = on_disk(move || {
        for text in texts {
            files.remove(text);
        }
    });
    if let Err(why) = removed.await {
        tracing::warn!("could not remove the files of an editor: {why}");
    }
}

pub(in crate::engine) fn known<A>(text: &LeftText<A>) -> KnownText {
    KnownText::of(text.file, &text.text)
}

/// How this draft is now, for a question about it.
pub(super) fn known_draft(draft: &Draft) -> KnownDraft {
    KnownDraft {
        version: draft.version,
        doubt: match draft.stage {
            DraftStage::Sent => Some(DraftDoubt::Sent),
            DraftStage::Missing => Some(DraftDoubt::Missing),
            DraftStage::Writing | DraftStage::Refused(_) => None,
        },
    }
}

/// What goes if a draft is thrown away.
pub(super) struct Lost<'a> {
    pub draft: &'a Draft,
    pub left: &'a Left,
    /// Whether the window shows the draft itself, at the version of now.
    pub has_form: bool,
}

impl Lost<'_> {
    /// What to ask first. `None` if the user has read all of it: `known` and `texts`
    /// are from the question before.
    pub fn question(&self, known: Option<KnownDraft>, texts: &[KnownText]) -> Option<String> {
        let now = known_draft(self.draft);
        let is_known = match known {
            Some(known) => known == now,
            None => self.has_form && now.doubt.is_none(),
        };
        if is_known && self.left.is_known(texts) {
            return None;
        }
        let news = known.filter(|known| *known != now);
        let news = news.map(|_| "This story has changed since the question.".to_string());
        let doubt = unclear(self.draft).map(String::from);
        let start = (!self.has_form).then(|| {
            let Draft { title, text, .. } = self.draft;
            start_of(&format!("{title}\n{text}"))
        });
        let parts = news.into_iter().chain(doubt).chain(start);
        let parts: Vec<String> = parts.chain(self.texts()).collect();
        Some(format!("{}\nThrow it away?", parts.join("\n")))
    }

    fn texts(&self) -> Option<String> {
        let draft = self.draft;
        self.left.told(|about| {
            let field = about.field.as_deref().map_or("Description", |id| {
                draft.names.get(id).map_or(id, String::as_str)
            });
            let field = named(&one_line(field));
            match one_line(draft.title.trim()).as_str() {
                "" => format!("The new story, {field}"),
                title => format!("{}, {field}", named(title)),
            }
        })
    }
}

/// What the user has to know about an earlier try.
pub(super) fn unclear(draft: &Draft) -> Option<&'static str> {
    known_draft(draft).doubt.map(|doubt| match doubt {
        DraftDoubt::Sent => "Jira may have this story already.",
        DraftDoubt::Missing => "Jira doesn't show this story.",
    })
}

fn has_text(draft: &Draft, left: &LeftText) -> bool {
    left.about.text_in(&input(draft)).trim() == left.text.trim()
}

impl State {
    fn next_for(&mut self, left: &LeftText) -> Next {
        let about = &left.about;
        let account: &Account = &about.account;
        let typed = about.with_text(&left.text);
        // There is never a second draft of this text.
        let made = self.new_stories.find_made_from(left.file, account.as_ref());
        if let Some(entry) = made {
            let is_there = has_text(&entry.draft, left) || entry.made_from == Some(known(left));
            let id = entry.draft.id;
            return match entry.turn.clone().try_lock_owned() {
                Ok(turn) if !entry.is_on_disk() => Next::Save(id, turn),
                Ok(_) if is_there => Next::Remove,
                Ok(_) | Err(_) => Next::Wait,
            };
        }
        if self.new_stories.is_used(known(left)) {
            return Next::Remove;
        }
        if let Some(entry) = self.edits.going_on(about.draft, account) {
            let is_there = about.text_in(&entry.edit.input).trim() == left.text.trim();
            entry.has_left_text |= !is_there;
            let is_safe = is_there && entry.is_surely_on_disk();
            return if is_safe { Next::Remove } else { Next::Wait };
        }
        let gone = self.edits.find_gone(about.draft, account);
        if gone.is_some_and(|edit| about.text_in(&edit.input).trim() == left.text.trim()) {
            return Next::Remove;
        }
        let entry = self.new_stories.find(about.draft, account.as_ref());
        // Whoever has its turn can be about to save it for the first time.
        let stays =
            |entry: &Entry| entry.is_kept || entry.is_sending || entry.turn.try_lock().is_err();
        if let Some(entry) = entry {
            let (draft, stays) = (&entry.draft, stays(entry));
            let is_on_disk = entry.is_on_disk();
            let is_there = has_text(draft, left);
            match stays {
                true if is_there && is_on_disk => return Next::Remove,
                true => return Next::Wait,
                // The user wrote nothing.
                false if about.is_same_as(&left.text, &input(draft)) => return Next::Remove,
                false => {}
            }
        }
        let mut draft = Draft::new(&typed.project, &typed.kind, &Template::default());
        draft.account.clone_from(account);
        let finished = &self.new_stories.finished;
        let is_story = |id| finished.iter().find(|one| one.id == id);
        let before = is_story(left.file);
        // The draft of a text has its ID, also after a crash. But the editor can save
        // more once the first words are a story, and that has the ID then.
        if before.is_none() {
            draft.id = left.file;
        }
        let mut draft = with_input(&draft, &typed);
        let finished = before.or_else(|| is_story(about.draft));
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
        let entry = Entry {
            made_from: Some(known(left)),
            is_kept: true,
            ..Entry::new(draft, None)
        };
        let (id, turn) = (entry.draft.id, entry.turn.clone().try_lock_owned());
        self.new_stories.open.push(entry);
        turn.map_or(Next::Wait, |turn| Next::Save(id, turn))
    }
}
