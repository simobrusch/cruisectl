//! What the user does on GitHub: the open form, the engine's question about it and
//! the answer. A form stays until it's certain that its deed was done, so that
//! nobody has to type a text twice.

mod form;
mod offers;
mod questions;
mod texts;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use jiff::Timestamp;
use uuid::Uuid;

pub(super) use form::OpenForm;
use form::TRY_AGAIN;
pub(super) use offers::Offer;

use super::dialogs::{Dialog, UNCHANGED};
use super::questions::Question;
use super::shown::Shown;
use super::typed::{TypedWord, Word};
use super::{App, Effect, Engine, Note};
use crate::domain::{Consent, Content, Deed, Doubt, Errand, ItemRef, MadeItem, PrId, Subject};
use crate::protocol::{ActionOutcome, ToEngine};
use crate::ui::Cmd;
use crate::ui::editor::Edited;
use crate::ui::forms::{self, Form, FormStep, Opened, Place, SEND, Wanted, text};
use crate::ui::hits::Target;

const ASIDE: &str = "This goes on. If it doesn't work, your text comes back.";
const NO_ANSWER: &str = "The engine asked something that this version doesn't know.";

/// A deed that the engine knows by this number.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    pub id: u64,
    /// The GitHub login that the user saw, which must not change on the way.
    pub me: Option<String>,
    pub errand: Errand,
    /// Whether the user has said yes, so that GitHub can have it.
    pub is_agreed: bool,
}

impl App {
    /// `None` if the command has nothing to do with GitHub here.
    pub(super) fn run_on_github(&mut self, cmd: Cmd) -> Option<Vec<Effect>> {
        let snapshot = self.snapshot.as_ref()?;
        let wanted = forms::wanted(cmd, &self.form_place(), snapshot)?;
        let me = snapshot.github_me.as_ref().map(|me| me.id.clone());
        match forms::open(&wanted, snapshot) {
            Ok(Opened::Form(form)) => return Some(self.show_form(form, me)),
            Ok(Opened::Deed(errand)) => return Some(self.send_new(me, *errand)),
            Err(why) => {
                if why == text::BEGUN {
                    // They can have sent it by now.
                    if let Wanted::Text(pr, ..) = &wanted {
                        self.read_talk_again(pr);
                    }
                }
                // A command names itself, as long as it can't do anything.
                let why = cmd.notice().unwrap_or(why);
                let offer = self.offer_in(&why);
                let why = self.with_keys(why);
                self.messages.inform_with(&why, offer);
            }
        }
        Some(Vec::new())
    }

    pub(in crate::ui) fn show_form(
        &mut self,
        form: Box<dyn Form>,
        me: Option<String>,
    ) -> Vec<Effect> {
        let form = self.with_kept_text(form, me);
        let request = form.form.first_draft();
        self.dialogs.push_front(Dialog::Form(Box::new(form)));
        let effects = request.map(|request| self.ask_draft_for_form(request));
        effects.unwrap_or_default()
    }

    pub(super) fn form_place(&self) -> Place {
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
            seen: None,
            tab: None,
            said: None,
            item,
        }
    }

    /// Whether there is a pull request whose story can be another one.
    pub(super) fn can_link(&self) -> bool {
        let snapshot = self.snapshot.as_ref();
        snapshot.is_some_and(|s| forms::wanted(Cmd::Link, &self.form_place(), s).is_some())
    }

    /// Whether the command does something with the workflow run or the pull request
    /// that is open or under the cursor.
    pub(super) fn works_on_runs(&self, cmd: Cmd) -> bool {
        let Some(snapshot) = self.snapshot.as_ref().filter(|_| !self.shows_no_item()) else {
            return false;
        };
        if self.is_for_work(cmd) {
            return false;
        }
        let place = self.form_place();
        let is_there = place.run.is_some() || place.pr.is_some();
        let wanted = forms::wanted(cmd, &place, snapshot).filter(|_| is_there);
        let is_for_run = |wanted: &Wanted| matches!(wanted, Wanted::Start(_) | Wanted::Deploy(..));
        let wanted = wanted.filter(is_for_run);
        wanted.is_some_and(|wanted| forms::open(&wanted, snapshot).is_ok())
    }

    /// Whether a comment is for the lines of a pull request here, and not for the story.
    pub(super) fn is_in_code(&self) -> bool {
        let snapshot = self.snapshot.as_ref();
        let wanted = snapshot.and_then(|s| forms::wanted(Cmd::Comment, &self.form_place(), s));
        !self.shows_no_item() && matches!(wanted, Some(forms::Wanted::Review(..)))
    }

    /// What the command opens for a pull request here, if it opens anything.
    pub(super) fn wants_on_pr(&self, cmd: Cmd) -> Option<forms::Wanted> {
        if self.is_for_work(cmd) {
            return None;
        }
        let snapshot = self.snapshot.as_ref().filter(|_| !self.shows_no_item())?;
        let wanted = forms::wanted(cmd, &self.form_place(), snapshot)?;
        forms::open(&wanted, snapshot).is_ok().then_some(wanted)
    }

    /// Whether the Review tab is in front, where a comment is for the pull request.
    pub(super) fn is_in_talk(&self) -> bool {
        let snapshot = self.snapshot.as_ref();
        let wanted = snapshot.and_then(|s| forms::wanted(Cmd::Comment, &self.form_place(), s));
        !self.shows_no_item() && matches!(wanted, Some(Wanted::Text(..)))
    }

    /// What is on the screen is old now, and the next key must not be about that.
    fn read_talk_again(&mut self, pr: &PrId) {
        let at = Subject::Talk(pr.clone());
        self.looks.read_again(&at);
        let others = self.panes.stories.values_mut();
        let others = others.map(|shelved| &mut shelved.detail);
        for detail in self.detail.iter_mut().chain(others) {
            detail.looks_mut().read_again(&at);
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

    pub(super) fn form(&mut self) -> Option<&mut OpenForm> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Form(form) => Some(&mut **form),
            _ => None,
        })
    }

    /// Also those that wait aside.
    pub(super) fn all_forms(&mut self) -> impl Iterator<Item = &mut OpenForm> {
        let open = self.dialogs.iter_mut().filter_map(|dialog| match dialog {
            Dialog::Form(form) => Some(&mut **form),
            _ => None,
        });
        open.chain(&mut self.aside)
    }

    pub(super) fn on_form_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let is_held = event.kind == KeyEventKind::Repeat;
        // Some terminals also tell this, or that Num Lock is on. For a form, it is the same key.
        let event = KeyEvent::new(event.code, event.modifiers);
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
        // What it asks can have changed right before, so the key was meant for something else.
        let is_answer = event == SEND || form.form.is_answer(event);
        if is_answer && (is_held || !form.takes_answers(now)) {
            return Vec::new();
        }
        let step = form.step(|form| form.on_key(event));
        form.follow_question();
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
            FormStep::Close => self.leave_form(),
            FormStep::Look(at) => {
                if let Some(form) = self.form() {
                    form.wanted = Some(at);
                }
            }
            FormStep::Edit(text) => return vec![Effect::EditText(text)],
            FormStep::Draft(request) => return self.ask_draft_for_form(request),
            FormStep::Done => {
                if let Some(detail) = &mut self.detail {
                    detail.end_selection();
                }
                return self.drop_text();
            }
            FormStep::Tell(request) => return self.tell_from_form(*request),
            FormStep::Send(errand) => return self.send_from_form(*errand),
        }
        Vec::new()
    }

    /// What became of the text in the user's editor.
    pub fn on_edited_text(&mut self, edited: Edited) {
        self.redraws += 1;
        if let Some(why) = &edited.why {
            self.messages.fail(why);
        }
        if self.on_agent_text(edited.text.as_deref()) {
            return;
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
        // It can be about what the form wanted before the last key.
        let is_wanted = form.looks.awaited() == form.wanted.as_ref();
        if let Some(content) = answer.as_ref().ok().filter(|_| is_wanted) {
            form.form.on_look(content);
            form.follow_question();
        }
        form.looks.answer(ask, answer);
        None
    }

    fn send_new(&mut self, me: Option<String>, errand: Errand) -> Vec<Effect> {
        let text = errand.deed.has_text().then(|| Uuid::new_v4().into());
        let errand = Errand {
            text: errand.text.or(text),
            ..errand
        };
        let id = self.last_id + 1;
        let asked = Asked {
            id,
            me,
            errand,
            is_agreed: false,
        };
        let effects = self.send_deed(asked, Consent::None);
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
        let Asked { id, me, errand, .. } = asked.clone();
        let is_agreed = consent != Consent::None;
        self.deeds.push(Asked { is_agreed, ..asked });
        vec![Effect::Send(ToEngine::Do {
            id,
            me,
            errand: Box::new(errand),
            consent,
        })]
    }

    /// The user has looked for it on GitHub.
    pub(super) fn settle_doubt(&mut self, doubt: Doubt, is_there: bool) -> Vec<Effect> {
        self.dialogs.pop_front();
        let Doubt { id, at, .. } = doubt;
        vec![Effect::Send(ToEngine::Settle { id, at, is_there })]
    }

    pub(super) fn on_deed_outcome(&mut self, id: u64, outcome: ActionOutcome) {
        let Some(index) = self.deeds.iter().position(|asked| asked.id == id) else {
            return;
        };
        let asked = self.deeds.remove(index);
        if let Some(pr) = talked_about(&asked.errand.deed) {
            self.read_talk_again(pr);
        }
        match outcome {
            ActionOutcome::Done(text) => {
                self.finish_form(id, &asked);
                if !text.is_empty() {
                    self.messages.inform(&text);
                }
            }
            ActionOutcome::Made {
                text,
                item,
                is_whole,
            } => {
                self.finish_form(id, &asked);
                self.tell_made(&text, item, is_whole);
            }
            ActionOutcome::Taken { text, since } => {
                self.keep_taken(&asked, since);
                self.messages.inform(&text);
                // It can have ended before we heard of this.
                self.follow_deeds();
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
            ActionOutcome::Choose { .. }
            | ActionOutcome::NeedsFields(_)
            | ActionOutcome::Replaced { .. } => {
                self.reopen_form(id);
                self.messages.fail(NO_ANSWER);
            }
        }
    }

    /// A click on the message opens what was made. Something new opens by itself.
    fn tell_made(&mut self, text: &str, item: Option<MadeItem>, is_whole: bool) {
        let (item, is_new) = match item {
            Some(MadeItem::Pr(pr)) => (Some(ItemRef::Pr(pr)), true),
            Some(MadeItem::Run { id, .. }) => (Some(ItemRef::Run(id)), true),
            // Who writes a comment has its pull request open.
            Some(MadeItem::Comment { pr, .. }) => (Some(ItemRef::Pr(pr)), false),
            None => (None, false),
        };
        self.made = item.clone().filter(|_| is_new);
        let offer = item.map(Target::Item);
        if is_whole {
            self.messages.inform_with(text, offer);
        } else {
            self.messages.fail_with(text, offer);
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
            taken: None,
            sent: None,
            shown: Shown::default(),
            ..form
        };
        self.dialogs.push_back(Dialog::Form(Box::new(form)));
    }

    pub(super) fn drop_form(&mut self, id: u64) {
        let is_its = |form: &OpenForm| form.waits_for == Some(id);
        self.aside.retain(|form| !is_its(form));
        self.dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Form(form) if is_its(form)));
    }
}

/// The pull request, if the deed changes what was said about it.
fn talked_about(deed: &Deed) -> Option<&PrId> {
    match deed {
        Deed::Answer { pr, .. }
        | Deed::ForgetAnswer { pr, .. }
        | Deed::Comment { pr, .. }
        | Deed::Reply { pr, .. }
        | Deed::Resolve { pr, .. }
        | Deed::Review { pr, .. } => Some(pr),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
