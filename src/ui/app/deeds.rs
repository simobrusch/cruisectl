//! What the user does on GitHub: the open form, the engine's question about it and
//! the answer. A form stays until it's certain that its deed was done, so that
//! nobody has to type a text twice.

mod form;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;

pub(super) use form::OpenForm;
use form::TRY_AGAIN;

use super::dialogs::{Dialog, UNCHANGED};
use super::questions::Question;
use super::shown::Shown;
use super::typed::{TypedWord, Word};
use super::{App, Effect, Engine, Note};
use crate::domain::{Consent, Content, Deed, ItemRef};
use crate::protocol::{ActionOutcome, ToEngine};
use crate::ui::Cmd;
use crate::ui::editor::Edited;
use crate::ui::forms::{self, Form, FormStep, Opened, Place};

const ASIDE: &str = "This goes on. If it doesn't work, your text comes back.";
const NO_ANSWER: &str = "The engine asked something that this version doesn't know.";

/// A deed that the engine knows by this number.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    pub id: u64,
    /// The GitHub login that the user saw, which must not change on the way.
    pub me: Option<String>,
    pub deed: Deed,
}

impl App {
    /// `None` if the command has nothing to do with GitHub here.
    pub(super) fn run_on_github(&mut self, cmd: Cmd) -> Option<Vec<Effect>> {
        let snapshot = self.snapshot.as_ref()?;
        let wanted = forms::wanted(cmd, &self.form_place(), snapshot)?;
        let me = snapshot.github_me.as_ref().map(|me| me.id.clone());
        match forms::open(&wanted, snapshot) {
            Ok(Opened::Form(form)) => self.show_form(form, me),
            Ok(Opened::Deed(deed)) => return Some(self.send_new(me, *deed)),
            // A command names itself, as long as it can't do anything.
            Err(why) => self.messages.inform(&cmd.notice().unwrap_or(why)),
        }
        Some(Vec::new())
    }

    pub(in crate::ui) fn show_form(&mut self, form: Box<dyn Form>, me: Option<String>) {
        let form = Box::new(OpenForm::new(form, me));
        self.dialogs.push_front(Dialog::Form(form));
    }

    fn form_place(&self) -> Place {
        let Some(snapshot) = &self.snapshot else {
            return Place::default();
        };
        if let Some(detail) = &self.detail {
            return detail.form_place(snapshot);
        }
        let page = self.pages.get(self.open);
        let item = page.and_then(|page| page.screen.current(snapshot));
        Place {
            pr: match &item {
                Some(ItemRef::Pr(pr)) => Some(pr.clone()),
                _ => None,
            },
            run: match &item {
                Some(ItemRef::Run(id)) => Some(*id),
                _ => None,
            },
            tab: None,
            item,
        }
    }

    /// Whether a command has nothing that it could be for.
    pub(super) fn shows_no_item(&self) -> bool {
        self.help.is_some() || self.panes.open().is_some() || self.snapshot.is_none()
    }

    /// Whether a form is open or behind a question.
    pub(super) fn has_form(&self) -> bool {
        let is_form = |dialog: &Dialog| matches!(dialog, Dialog::Form(_));
        self.dialogs.iter().any(is_form)
    }

    fn form(&mut self) -> Option<&mut OpenForm> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Form(form) => Some(&mut **form),
            _ => None,
        })
    }

    pub(super) fn on_form_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let Some(form) = self.form().filter(|form| form.shown.was_drawn()) else {
            return Vec::new();
        };
        if form.waits_for.is_some() {
            if event.code == KeyCode::Esc {
                self.put_aside();
            }
            return Vec::new();
        }
        if event == TRY_AGAIN && form.has_failed() {
            form.looks.retry();
            return self.sync();
        }
        let step = form.step(|form| form.on_key(event));
        self.on_form_step(step)
    }

    /// The form goes, but comes back if its deed wasn't done.
    fn put_aside(&mut self) {
        if let Some(Dialog::Form(form)) = self.dialogs.pop_front() {
            self.aside.push(*form);
            self.messages.inform(ASIDE);
        }
    }

    pub(super) fn on_form_step(&mut self, step: FormStep) -> Vec<Effect> {
        match step {
            FormStep::Stay => {}
            FormStep::Close => {
                self.dialogs.pop_front();
            }
            FormStep::Look(at) => {
                if let Some(form) = self.form() {
                    form.wanted = Some(at);
                }
            }
            FormStep::Edit(text) => return vec![Effect::EditText(text)],
            FormStep::Send(deed) => {
                let me = self.form().and_then(|form| form.me.clone());
                let effects = self.send_new(me, *deed);
                let id = (!effects.is_empty()).then_some(self.last_id);
                if let Some(form) = self.form() {
                    form.waits_for = id;
                }
                return effects;
            }
        }
        Vec::new()
    }

    /// What became of the text in the user's editor.
    pub fn on_edited_text(&mut self, edited: Edited) {
        self.redraws += 1;
        if let Some(why) = &edited.why {
            self.messages.fail(why);
        }
        if let Some((form, text)) = self.form().zip(edited.text) {
            form.form.on_text(text);
        }
    }

    /// What the open form shows is asked for before anything behind it, because
    /// the engine answers only the last question for sure.
    pub(super) fn ask_for_form(&mut self, now: Timestamp) -> Option<Effect> {
        let ask = self.last_ask + 1;
        let form = self.form()?;
        let at = form.looks.due(form.wanted.iter().cloned().collect(), now)?;
        form.looks.ask(ask, at.clone(), now);
        self.last_ask = ask;
        self.looks.forget_question();
        if let Some(detail) = &mut self.detail {
            detail.looks_mut().forget_question();
        }
        Some(Effect::Send(ToEngine::Look { ask, at }))
    }

    /// Gives the answer back if it isn't for a form.
    pub(super) fn take_form_look(
        &mut self,
        ask: u64,
        answer: Result<Box<Content>, String>,
    ) -> Option<Result<Box<Content>, String>> {
        let Some(form) = self.form().filter(|form| form.looks.waits_for(ask)) else {
            return Some(answer);
        };
        if let Ok(content) = &answer {
            form.form.on_look(content);
        }
        form.looks.answer(ask, answer);
        None
    }

    fn send_new(&mut self, me: Option<String>, deed: Deed) -> Vec<Effect> {
        let id = self.last_id + 1;
        let effects = self.send_deed(Asked { id, me, deed }, Consent::None);
        if !effects.is_empty() {
            self.last_id = id;
        }
        effects
    }

    /// An answer keeps the number of its question, so that the engine knows which
    /// one it is. Without an engine nothing is sent, and the form is there again.
    pub(super) fn send_deed(&mut self, asked: Asked, consent: Consent) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            self.reopen_form(asked.id);
            return Vec::new();
        }
        let Asked { id, me, deed } = asked.clone();
        self.deeds.push(asked);
        vec![Effect::Send(ToEngine::Do {
            id,
            me,
            errand: Box::new(deed.into()),
            consent,
        })]
    }

    pub(super) fn on_deed_outcome(&mut self, id: u64, outcome: ActionOutcome) {
        let Some(index) = self.deeds.iter().position(|asked| asked.id == id) else {
            return;
        };
        let asked = self.deeds.remove(index);
        match outcome {
            ActionOutcome::Done(text)
            | ActionOutcome::Made { text, .. }
            | ActionOutcome::Taken(text) => {
                self.drop_form(id);
                if !text.is_empty() {
                    self.messages.inform(&text);
                }
            }
            ActionOutcome::NeedsConfirmation(text) => {
                self.ask_first(id, Question::deed(&text, asked).into());
            }
            ActionOutcome::NeedsTyped { question, .. } => {
                let typed = TypedWord::new(&question, asked);
                self.ask_first(id, Dialog::Typed(Box::new(typed)));
            }
            ActionOutcome::Failed(text) | ActionOutcome::Busy(text) => {
                self.reopen_form(id);
                self.messages.fail(&text);
            }
            // These are for stories.
            ActionOutcome::Choose { .. } | ActionOutcome::NeedsFields(_) => {
                self.reopen_form(id);
                self.messages.fail(NO_ANSWER);
            }
        }
    }

    /// A question about the open form comes before it, and any other waits.
    fn ask_first(&mut self, id: u64, question: Dialog) {
        let is_its =
            |dialog: &Dialog| matches!(dialog, Dialog::Form(form) if form.waits_for == Some(id));
        match self.dialogs.iter().position(is_its) {
            Some(index) => self.dialogs.insert(index, question),
            None => self.dialogs.push_back(question),
        }
    }

    pub(super) fn on_typed_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let Some(Dialog::Typed(typed)) = self.dialogs.front_mut() else {
            return Vec::new();
        };
        let word = typed.on_key(event, now);
        if word == Word::Open {
            return Vec::new();
        }
        let asked = typed.asked().clone();
        self.dialogs.pop_front();
        match word {
            Word::Typed(text) => self.send_deed(asked, Consent::Typed(text)),
            _ => {
                self.messages.inform(UNCHANGED);
                self.reopen_form(asked.id);
                Vec::new()
            }
        }
    }

    /// Nothing was done, or nobody knows, so the user can go on with the form.
    pub(super) fn reopen_form(&mut self, id: u64) {
        let is_its = |form: &OpenForm| form.waits_for == Some(id);
        if let Some(index) = self.aside.iter().position(is_its) {
            let form = self.aside.remove(index);
            self.come_back(form);
        } else if let Some(form) = self.form().filter(|form| is_its(form)) {
            form.waits_for = None;
        }
    }

    /// As if it was never shown, and behind what is open now.
    fn come_back(&mut self, form: OpenForm) {
        let form = OpenForm {
            waits_for: None,
            shown: Shown::default(),
            ..form
        };
        self.dialogs.push_back(Dialog::Form(Box::new(form)));
    }

    fn drop_form(&mut self, id: u64) {
        let is_its = |form: &OpenForm| form.waits_for == Some(id);
        self.aside.retain(|form| !is_its(form));
        self.dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Form(form) if is_its(form)));
    }

    /// Nobody will say what became of the deeds on their way. The texts stay.
    pub(super) fn lose_deeds(&mut self) {
        self.deeds.clear();
        if let Some(form) = self.form() {
            form.waits_for = None;
            form.looks.forget_question();
        }
        for form in std::mem::take(&mut self.aside) {
            self.come_back(form);
        }
    }
}

#[cfg(test)]
mod tests;
