//! The texts of forms. None gets lost before it's certain that GitHub has it.

use uuid::Uuid;

use super::{Asked, OpenForm};
use crate::domain::{DeedId, Errand, ItemRef, KeptText, Person, ReviewDraft};
use crate::protocol::{DraftRequest, ToEngine};
use crate::ui::app::dialogs::Dialog;
use crate::ui::app::questions::Question;
use crate::ui::app::{App, Effect, Engine, Note};
use crate::ui::forms::Form;
use crate::ui::screens::detail::Detail;

const BACK: &str = "Your last text is back. It may not be on GitHub.";
const NOT_DONE: &str = "GitHub didn't do this, so your text is back. The log says why.";
const NOT_LISTED: &str = "It isn't in the lists yet. Try again in a moment.";
const STOPPED: &str = "The engine stopped before it answered.";

/// A deed that GitHub has taken but not done.
#[derive(Debug)]
pub struct Taken {
    id: DeedId,
    /// Whether a snapshot had it. The first ones after the answer can be older.
    was_seen: bool,
    misses: u8,
}

impl Taken {
    /// Whether the deed is settled, going by this snapshot.
    fn is_settled(&mut self, is_listed: bool) -> bool {
        self.was_seen |= is_listed;
        self.misses += u8::from(!is_listed);
        !is_listed && (self.was_seen || self.misses > 1)
    }
}

impl App {
    /// Fills in the newest text that was written in such a form and may not be on
    /// GitHub. Another form can have it already.
    pub(super) fn with_kept_text(
        &mut self,
        mut form: Box<dyn Form>,
        me: Option<String>,
    ) -> OpenForm {
        let is_free = |text: &&KeptText| {
            let mut others = self.aside.iter();
            others.all(|other| other.text != text.id)
        };
        let texts = self.snapshot.iter().flat_map(|snapshot| &snapshot.texts);
        let mut texts = texts.filter(is_free);
        let kept = texts.find(|text| form.on_kept(&text.deed)).map(|x| x.id);
        let form = OpenForm::new(form, me);
        match kept {
            Some(text) => {
                self.messages.inform(BACK);
                OpenForm { text, ..form }
            }
            None => form,
        }
    }

    /// The user leaves the open form. A text that the engine has kept goes only
    /// after a yes.
    pub(super) fn leave_form(&mut self) {
        let id = self.form().map(|form| form.text);
        let texts = self.snapshot.iter().flat_map(|snapshot| &snapshot.texts);
        let is_kept = |id: &Uuid| texts.into_iter().any(|text| text.id == *id);
        match id.filter(is_kept) {
            Some(id) => self.dialogs.push_front(Question::drop_text(id).into()),
            None => self.close_form(),
        }
    }

    pub(in crate::ui::app) fn close_form(&mut self) {
        if matches!(self.dialogs.front(), Some(Dialog::Form(_))) {
            self.dialogs.pop_front();
        }
    }

    pub(in crate::ui::app) fn drop_text(&mut self, id: Uuid) -> Vec<Effect> {
        self.ask_draft(DraftRequest::DropText(id))
            .map(|(_, effect)| effect)
            .into_iter()
            .collect()
    }

    /// Returns the number of the question too.
    fn ask_draft(&mut self, request: DraftRequest) -> Option<(u64, Effect)> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return None;
        }
        self.last_ask += 1;
        let ask = self.last_ask;
        Some((ask, Effect::Send(ToEngine::Draft { ask, request })))
    }

    pub(super) fn ask_draft_for_form(&mut self, request: DraftRequest) -> Vec<Effect> {
        let Some((ask, effect)) = self.ask_draft(request) else {
            return Vec::new();
        };
        if let Some(form) = self.form() {
            form.draft_ask = Some(ask);
        }
        vec![effect]
    }

    pub(in crate::ui::app) fn on_draft(
        &mut self,
        ask: u64,
        answer: &Result<Option<Box<ReviewDraft>>, String>,
    ) {
        if let Err(why) = answer {
            self.messages.fail(why);
        }
        if let Some(form) = self.form().filter(|form| form.draft_ask == Some(ask)) {
            form.draft_ask = None;
            let answer = answer.as_ref().map(Option::as_deref);
            form.form.on_draft(answer.map_err(String::as_str));
        }
    }

    /// Sends what the open form decided. If the login changed since it was opened,
    /// the user decides first whether that is all right.
    pub(super) fn send_from_form(&mut self, errand: Errand) -> Vec<Effect> {
        let Some(form) = self.form() else {
            return Vec::new();
        };
        let errand = Errand {
            text: errand.deed.has_text().then_some(form.text),
            ..errand
        };
        let me = form.me.clone();
        let now = self.snapshot.as_ref().and_then(|s| s.github_me.clone());
        if let Some(now) = now.filter(|now| me.as_ref() != Some(&now.id)) {
            let question = Question::other_login(now, errand);
            self.dialogs.push_front(question.into());
            return Vec::new();
        }
        let effects = self.send_new(me, errand);
        let id = (!effects.is_empty()).then_some(self.last_id);
        if let Some(form) = self.form() {
            form.waits_for = id;
        }
        effects
    }

    /// The user has said yes to this login. If it is another one by now, the yes
    /// was not about that.
    pub(in crate::ui::app) fn go_on_as(&mut self, me: &Person, errand: Errand) -> Vec<Effect> {
        let now = self.snapshot.as_ref().and_then(|s| s.github_me.as_ref());
        if now.is_none_or(|now| now.id != me.id) {
            return Vec::new();
        }
        if let Some(form) = self.form() {
            form.me = Some(me.id.clone());
        }
        self.send_from_form(errand)
    }

    /// GitHub has the deed but can still refuse it, so its form only goes aside.
    pub(super) fn keep_taken(&mut self, asked: &Asked) {
        let is_its = |form: &OpenForm| form.waits_for == Some(asked.id);
        let of_dialog =
            |dialog: &Dialog| matches!(dialog, Dialog::Form(form) if is_its(form.as_ref()));
        let place = self.dialogs.iter().position(of_dialog);
        if let Some(Dialog::Form(form)) = place.and_then(|place| self.dialogs.remove(place)) {
            self.aside.push(*form);
        }
        if let Some(form) = self.aside.iter_mut().find(|form| is_its(form)) {
            form.waits_for = None;
            form.taken = Some(Taken {
                id: DeedId::of(asked.me.as_deref(), &asked.errand.deed),
                was_seen: false,
                misses: 0,
            });
        }
    }

    /// Goes by a new snapshot.
    pub(in crate::ui::app) fn follow_deeds(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if !std::mem::replace(&mut self.told_texts, true) {
            match snapshot.texts.len() {
                0 => {}
                1 => self.messages.inform(
                    "One of your texts may not be on GitHub. Go on where you wrote it, or see \
                     the log.",
                ),
                many => self.messages.inform(&format!(
                    "{many} of your texts may not be on GitHub. Go on where you wrote them."
                )),
            }
        }
        let is_settled = |form: &mut OpenForm| {
            let is_listed = |id: &DeedId| snapshot.doubts.iter().any(|doubt| doubt.id == *id);
            form.taken
                .as_mut()
                .is_some_and(|taken| taken.is_settled(is_listed(&taken.id)))
        };
        let settled: Vec<OpenForm> = self.aside.extract_if(.., is_settled).collect();
        let texts: Vec<Uuid> = snapshot.texts.iter().map(|text| text.id).collect();
        for form in settled {
            // The engine keeps the text only if GitHub didn't do it.
            if texts.contains(&form.text) {
                self.come_back(form);
                self.messages.fail(NOT_DONE);
            }
        }
        if let Some(item) = self.made.clone()
            && self.dialogs.is_empty()
            && self.prompt.is_none()
            && self.help.is_none()
            && self.panes.open().is_none()
            && self.open_item(&item)
        {
            self.made = None;
        }
    }

    pub(in crate::ui::app) fn open_made(&mut self, item: &ItemRef) {
        let opened = self.snapshot.as_ref().map(|s| Detail::open(item, s));
        let Some(Ok(detail)) = opened else {
            return self.messages.inform(NOT_LISTED);
        };
        self.help = None;
        if self.panes.open().is_some() {
            // The program there goes on without its pane.
            self.put_story(self.panes.focused(), detail);
        } else {
            self.open_item(item);
        }
    }

    /// Whether the end of the program could lose a text. What GitHub has taken is
    /// on disk.
    pub(in crate::ui::app) fn has_text_at_risk(&self) -> bool {
        self.deeds.iter().any(|asked| asked.is_agreed)
            || self.aside.iter().any(|form| form.taken.is_none())
    }

    pub(in crate::ui::app) fn ask_to_quit(&mut self) -> Vec<Effect> {
        if self.has_text_at_risk() {
            self.dialogs.push_front(Question::quit().into());
            return Vec::new();
        }
        self.quit()
    }

    /// Nobody will say what became of the deeds on their way. The texts stay.
    pub(in crate::ui::app) fn lose_deeds(&mut self) {
        self.deeds.clear();
        if let Some(form) = self.form() {
            form.waits_for = None;
            form.looks.forget_question();
            if form.draft_ask.take().is_some() {
                form.form.on_draft(Err(STOPPED));
            }
        }
        // The next engine still knows what GitHub has taken.
        let lost = |form: &mut OpenForm| form.taken.is_none();
        let lost: Vec<OpenForm> = self.aside.extract_if(.., lost).collect();
        for form in lost {
            self.come_back(form);
        }
    }
}
