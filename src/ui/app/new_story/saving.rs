//! What of a new story is on its way to the engine, and what is still in the
//! user's editor.

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::{App, Effect, Engine, What, Writing, Yes};
use crate::domain::{FoundText, KnownText, StoryRequest, Typing, start_of};
use crate::story_draft::{EditedText, EditorFile};
use crate::ui::app::questions::Question;
use crate::ui::editor::Edited;
use crate::ui::screens::new_story::Wish;

/// So often at most, a text that is being typed goes to the engine.
const PAUSE: SignedDuration = SignedDuration::from_millis(500);
const FOUND: &str = "A text for this story was still in your editor when its window was closed:";
const WAITS: &str = "The other text waits. Open this story again to use it.";

/// A save on its way.
#[derive(Clone, Copy, Debug)]
pub(super) struct Keeping {
    pub ask: u64,
    version: Uuid,
}

/// A file of the editor whose text is in the form. It goes once the engine has
/// saved that.
#[derive(Debug)]
pub(super) struct Carried {
    text: KnownText,
    /// Says that this window still needs it.
    _file: Option<EditorFile>,
    /// The first question that had its text.
    sent_in: Option<u64>,
}

/// A text that the user may want, or not.
#[derive(Debug)]
pub(super) struct Offer {
    field: Option<String>,
    text: String,
    file: Option<KnownText>,
    guard: Option<EditorFile>,
}

impl Writing {
    /// Names the text of the form anew. Goes with everything that saves it.
    pub fn typing(&mut self) -> Typing {
        let now = Uuid::new_v4();
        let seen = self.seen.clone();
        self.seen.push(now);
        Typing {
            seen,
            now,
            edited: self.carried.iter().map(|one| one.text).collect(),
            edits: self.edits.clone(),
        }
    }

    /// This question has all that the form has.
    pub fn note_sent(&mut self, ask: u64) {
        for one in &mut self.carried {
            one.sent_in = one.sent_in.or(Some(ask));
        }
    }

    /// The engine has saved this. Older versions can't come back.
    pub(super) fn note_kept(&mut self, kept: Keeping) {
        let at = self.seen.iter().position(|seen| *seen == kept.version);
        self.seen.drain(..at.unwrap_or(0));
        self.carried
            .retain(|one| one.sent_in.is_none_or(|ask| ask > kept.ask));
    }

    /// Nobody knows what the engine got.
    pub fn lose_answers(&mut self) {
        self.keeping = None;
        for one in &mut self.carried {
            one.sent_in = None;
        }
    }
}

impl App {
    /// Saves what is new, if nothing is on its way and the last time is long
    /// enough ago.
    pub(in crate::ui::app) fn keep_story(&mut self, now: Timestamp) -> Option<Effect> {
        let writing = self.writing()?;
        let is_soon = writing
            .kept_at
            .is_some_and(|at| (SignedDuration::ZERO..PAUSE).contains(&now.duration_since(at)));
        if writing.keeping.is_some() || writing.waits_for.is_some() || is_soon {
            return None;
        }
        let effect = self.keep_now()?;
        if let Some(writing) = self.writing() {
            writing.kept_at = Some(now);
        }
        Some(effect)
    }

    /// Saves what is new at once. The engine does one after the other.
    pub(in crate::ui::app) fn keep_now(&mut self) -> Option<Effect> {
        let is_dirty = self.writing().is_some_and(|writing| writing.is_dirty);
        if !is_dirty || self.engine != Engine::Connected {
            return None;
        }
        let (account, id, input) = self.typed()?;
        let typing = self.writing()?.typing();
        let version = typing.now;
        let title = input.title.trim().to_string();
        let name = self.edited_key().unwrap_or(title);
        let request = StoryRequest::Keep { id, typing, input };
        let effect = self.ask(account, request, What::Keep, &name);
        let ask = self.last_ask;
        let writing = self.writing()?;
        writing.is_dirty = false;
        writing.keeping = Some(Keeping { ask, version });
        writing.note_sent(ask);
        Some(effect)
    }

    pub(super) fn send_story(&mut self, confirmed: bool) -> Vec<Effect> {
        let is_connected = self.engine == Engine::Connected;
        let Some(form) = self.writing().and_then(|writing| writing.form.as_mut()) else {
            return Vec::new();
        };
        if let Some(why) = form.objection() {
            form.problem = Some(why);
            return Vec::new();
        }
        if !is_connected {
            self.say_alone();
            return Vec::new();
        }
        form.problem = None;
        let agreed = self.writing().is_some_and(|writing| writing.is_agreed);
        let Some((account, id, input)) = self.typed() else {
            return Vec::new();
        };
        let Some(typing) = self.writing().map(Writing::typing) else {
            return Vec::new();
        };
        let title = input.title.trim().to_string();
        let name = self.edited_key().unwrap_or(title);
        let request = StoryRequest::Send {
            id,
            typing,
            input,
            agreed,
            confirmed,
        };
        let effect = self.ask(account, request, What::Send, &name);
        let ask = self.last_ask;
        if let Some(writing) = self.writing() {
            writing.waits_for = Some(ask);
            writing.note_sent(ask);
            writing.is_dirty = false;
            writing.is_typed = true;
        }
        vec![effect]
    }

    /// Lends a text to the user's editor. The rest is saved before.
    pub(super) fn edit(&mut self, field: Option<String>) -> Vec<Effect> {
        let saved = self.keep_now();
        let typed = self.typed();
        let edits = self.writing().and_then(|writing| writing.edits.clone());
        let edit = typed.map(|(account, draft, input)| {
            Effect::Edit(Box::new(EditedText {
                draft,
                account,
                edits,
                field,
                input,
            }))
        });
        saved.into_iter().chain(edit).collect()
    }

    /// What became of the text in the user's editor.
    pub fn on_edited(&mut self, edited: Edited) {
        self.redraws += 1;
        let Some(edited) = self.on_edited_post(edited) else {
            return;
        };
        let Some(writing) = self.writing() else {
            return;
        };
        let Some(form) = writing.form.as_mut() else {
            return;
        };
        let Edited { text, file, why } = edited;
        let offer = text.map(|text| Offer {
            field: form.edited_field(),
            file: file.as_ref().map(|file| KnownText::of(file.id, &text)),
            text,
            guard: file,
        });
        form.problem.clone_from(&why);
        let Some(offer) = offer else {
            return;
        };
        let start = start_of(&offer.text);
        writing.offer = Some(offer);
        match why {
            None => self.use_offer(),
            Some(why) => self.ask_about_offer(&format!(
                "{why}\nIt saved this:\n{start}\nUse what it saved?"
            )),
        }
    }

    /// Asks about a text that a closed window left.
    pub(super) fn offer_found(&mut self, found: FoundText) {
        let Some(writing) = self.writing() else {
            return;
        };
        // Closing the form must not throw it away.
        writing.is_typed = true;
        let form = writing.form.as_ref();
        if form.is_some_and(|form| form.has_text(found.field.as_deref())) {
            let start = found.start();
            writing.offer = Some(Offer {
                field: found.field,
                file: Some(KnownText::of(found.file, &found.text)),
                text: found.text,
                guard: None,
            });
            let text = format!("{FOUND}\n{start}\nUse it instead of the one in the draft?");
            self.ask_about_offer(&text);
        }
    }

    fn ask_about_offer(&mut self, text: &str) {
        let mut question = Question::story(text, Yes::UseText);
        question.after_no = Some(WAITS);
        self.dialogs.push_front(question.into());
    }

    pub(super) fn use_offer(&mut self) {
        let Some(writing) = self.writing() else {
            return;
        };
        let (Some(offer), Some(form)) = (writing.offer.take(), writing.form.as_mut()) else {
            return;
        };
        form.problem = None;
        let wish = form.on_edited(offer.field.as_deref(), offer.text);
        writing.carried.extend(offer.file.map(|text| Carried {
            text,
            _file: offer.guard,
            sent_in: None,
        }));
        if wish == Wish::Keep {
            self.has_typed();
        }
    }
}
