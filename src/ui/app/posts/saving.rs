//! What of a comment is on its way to the engine, and what is still in the user's
//! editor.

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::{App, Effect, Engine, PostYes, Question, What};
use crate::domain::{FoundText, KnownText, PostRequest, Typing, start_of};
use crate::story_draft::{EditedPost, EditorFile};
use crate::ui::editor::Edited;

/// So often at most, a text that is being typed goes to the engine.
const PAUSE: SignedDuration = SignedDuration::from_millis(500);
const FOUND: &str = "A text for this was still in your editor when its window was closed:";
const WAITS: &str = "The other text waits. Open this again to use it.";

#[derive(Debug, Default)]
pub(super) struct Saves {
    /// The versions that this window knows, the newest last.
    seen: Vec<Uuid>,
    /// The last save on its way: the number of the question and the version.
    keeping: Option<(u64, Uuid)>,
    kept_at: Option<Timestamp>,
    carried: Vec<Carried>,
    offer: Option<Offer>,
}

/// A file of the editor whose text is in the form. It goes once the engine has
/// saved that.
#[derive(Debug)]
struct Carried {
    text: KnownText,
    /// Says that this window still needs it.
    _file: Option<EditorFile>,
    /// The first question that had its text.
    sent_in: Option<u64>,
}

/// A text that the user may want, or not.
#[derive(Debug)]
struct Offer {
    text: String,
    file: Option<KnownText>,
    guard: Option<EditorFile>,
}

impl Saves {
    pub fn begin(&mut self, version: Uuid) {
        self.seen = vec![version];
    }

    pub fn seen(&self) -> &[Uuid] {
        &self.seen
    }

    /// Names the text of the form anew. Goes with everything that saves it.
    pub fn typing(&mut self) -> Typing {
        let now = Uuid::new_v4();
        let seen = self.seen.clone();
        self.seen.push(now);
        Typing {
            seen,
            now,
            edited: self.carried.iter().map(|one| one.text).collect(),
            edits: None,
        }
    }

    /// This question has all that the form has.
    pub fn note_sent(&mut self, ask: u64) {
        for one in &mut self.carried {
            one.sent_in = one.sent_in.or(Some(ask));
        }
    }

    /// The engine has saved what this question had. Older versions can't come
    /// back. `false` if it was another question.
    pub fn note_kept(&mut self, ask: u64) -> bool {
        let Some((_, version)) = self.keeping.take_if(|(number, _)| *number == ask) else {
            return false;
        };
        let at = self.seen.iter().position(|seen| *seen == version);
        self.seen.drain(..at.unwrap_or(0));
        self.carried
            .retain(|one| one.sent_in.is_none_or(|number| number > ask));
        true
    }

    /// The question that has the newest text, until the engine has saved it.
    pub fn last(&self) -> Option<u64> {
        self.keeping.map(|(ask, _)| ask)
    }

    /// Whether this question was the save on its way, which is over now.
    pub fn has_failed(&mut self, ask: u64) -> bool {
        self.keeping.take_if(|(number, _)| *number == ask).is_some()
    }

    /// Nobody knows what the engine got.
    pub fn lose_answers(&mut self) {
        self.keeping = None;
        for one in &mut self.carried {
            one.sent_in = None;
        }
    }

    fn is_soon(&self, now: Timestamp) -> bool {
        let is_soon = |at| (SignedDuration::ZERO..PAUSE).contains(&now.duration_since(at));
        self.kept_at.is_some_and(is_soon)
    }
}

impl App {
    /// Saves what is new, if nothing is on its way and the last time is long
    /// enough ago.
    pub(in crate::ui::app) fn keep_post(&mut self, now: Timestamp) -> Option<Effect> {
        let posting = self.posting()?;
        let has_to_wait = posting.saves.keeping.is_some() || posting.waits_for.is_some();
        if has_to_wait || posting.saves.is_soon(now) {
            return None;
        }
        let effect = self.keep_post_now()?;
        if let Some(posting) = self.posting() {
            posting.saves.kept_at = Some(now);
        }
        Some(effect)
    }

    /// Saves what is new at once. The engine does one after the other.
    pub(in crate::ui::app) fn keep_post_now(&mut self) -> Option<Effect> {
        let is_connected = self.engine == Engine::Connected;
        let posting = self.posting().filter(|x| x.is_dirty && is_connected)?;
        let (account, post) = (posting.account.clone(), posting.typed()?);
        let version = post.typing.now;
        let effect = self.ask_post(account, PostRequest::Keep(post), What::Keep);
        let ask = self.last_ask;
        let posting = self.posting()?;
        posting.is_dirty = false;
        posting.saves.keeping = Some((ask, version));
        posting.saves.note_sent(ask);
        Some(effect)
    }

    /// Lends the text to the user's editor. The rest is saved before.
    pub(super) fn edit_post(&mut self) -> Vec<Effect> {
        let saved = self.keep_post_now();
        let edit = self.posting().and_then(|posting| {
            let sheet = posting.sheet.as_ref()?;
            let about = EditedPost {
                draft: sheet.id,
                account: posting.account.clone(),
                key: sheet.page().key.clone(),
                kind: sheet.page().kind.clone(),
                input: sheet.input(),
            };
            posting.is_lent = true;
            Some(Effect::EditPost(Box::new(about)))
        });
        saved.into_iter().chain(edit).collect()
    }

    /// Takes what became of the text in the user's editor, or gives it back if
    /// it isn't about a comment.
    pub(in crate::ui::app) fn on_edited_post(&mut self, edited: Edited) -> Option<Edited> {
        let posting = self.posting().filter(|posting| posting.is_lent);
        let Some(posting) = posting else {
            return Some(edited);
        };
        posting.is_lent = false;
        let Edited { text, file, why } = edited;
        if let Some(sheet) = &mut posting.sheet {
            sheet.problem.clone_from(&why);
        }
        let text = text?;
        let start = start_of(&text);
        posting.saves.offer = Some(Offer {
            file: file.as_ref().map(|file| KnownText::of(file.id, &text)),
            text,
            guard: file,
        });
        match why {
            None => self.use_left_text(),
            Some(why) => self.ask_about_left(&format!(
                "{why}\nIt saved this:\n{start}\nUse what it saved?"
            )),
        }
        None
    }

    /// Asks about a text that a closed window left.
    pub(super) fn offer_left(&mut self, found: FoundText) {
        let start = found.start();
        if let Some(posting) = self.posting() {
            posting.saves.offer = Some(Offer {
                file: Some(KnownText::of(found.file, &found.text)),
                text: found.text,
                guard: None,
            });
            let text = format!("{FOUND}\n{start}\nUse it instead of the one in the draft?");
            self.ask_about_left(&text);
        }
    }

    fn ask_about_left(&mut self, text: &str) {
        let question = Question::post(text, PostYes::UseText).after_no(WAITS);
        self.dialogs.push_front(question.into());
    }

    pub(super) fn use_left_text(&mut self) {
        let Some(posting) = self.posting() else {
            return;
        };
        let (Some(offer), Some(sheet)) = (posting.saves.offer.take(), posting.sheet.as_mut())
        else {
            return;
        };
        sheet.problem = None;
        sheet.on_edited(offer.text);
        posting.saves.carried.extend(offer.file.map(|text| Carried {
            text,
            _file: offer.guard,
            sent_in: None,
        }));
        self.has_typed_post();
    }
}
