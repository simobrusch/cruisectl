//! What the engine asks about an action, and the keys that answer it.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use uuid::Uuid;

use super::address::Address;
use super::choices::{Choices, Reaction};
use super::deeds::OpenForm;
use super::ideas::Ideas;
use super::keys::is_plain;
use super::menu::{Menu, Picked};
use super::new_story::{NOT_HERE, Writing};
use super::pasted::Texts;
use super::posts::Posting;
use super::questions::{Answer, Question, ToShow};
use super::sprints::SprintBox;
use super::start_agent::Starting;
use super::typed::TypedWord;
use super::{App, Effect};
use crate::domain::{Action, Consent, PostRequest, StoryRequest};
use crate::protocol::{ActionOutcome, ToEngine};
use crate::ui::hits::Hits;
use crate::ui::theme::Theme;

pub(super) const UNCHANGED: &str = "Nothing was changed.";
/// After a cancelled undo, which would hide the older ones for good.
pub(super) const STILL_FIRST: &str =
    "Nothing was changed. The next undo asks this again, and u there skips it.";
/// Leaves out the undo that a question is about.
pub(super) const SKIP: char = 'u';
const NOT_FOR_THIS_ACCOUNT: &str = "The Jira account changed, so nothing was changed.";
const NO_CHOICE: &str = "Jira needs an answer, but didn't say which. Move the story in Jira.";

/// A box over the screen. Only its keys work until it is answered.
#[derive(Debug)]
pub(super) enum Dialog {
    /// Needs a yes or a no.
    Question(Question),
    Choices(Choices),
    /// Only to be read.
    Address(Address),
    /// What can be done with an item.
    Menu(Menu),
    /// A new story that is being written.
    Story(Box<Writing>),
    /// A comment that is being written, or time.
    Post(Box<Posting>),
    /// What an AI suggests.
    Ideas(Box<Ideas>),
    /// What a sprint needs before it is created, starts or ends.
    Sprint(Box<SprintBox>),
    /// How an agent starts for a story.
    Agent(Box<Starting>),
    /// What the user fills in for GitHub.
    Form(Box<OpenForm>),
    /// Needs a certain word instead of a yes.
    Typed(Box<TypedWord>),
}

/// An action that the engine has not answered yet.
pub(super) struct Sent {
    id: u64,
    action: Action,
    /// The question that this answers, with the answers in it.
    question: Option<Dialog>,
    /// Whether it was for another account than the one of now.
    is_foreign: bool,
}

impl Sent {
    pub fn new(id: u64, action: Action) -> Self {
        Self {
            id,
            action,
            question: None,
            is_foreign: false,
        }
    }

    pub fn forget_account(&mut self) {
        self.question = None;
        self.is_foreign = true;
    }
}

impl From<Question> for Dialog {
    fn from(question: Question) -> Self {
        Self::Question(question)
    }
}

impl Dialog {
    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        waiting: usize,
        hits: &Hits,
    ) {
        match self {
            Self::Question(question) => question.draw(frame, body, theme, now, waiting, hits),
            Self::Choices(choices) => choices.draw(frame, body, theme, now, waiting, hits),
            Self::Address(address) => address.draw(frame, body, theme, now, waiting, hits),
            Self::Menu(menu) => menu.draw(frame, body, theme, now, hits),
            Self::Story(writing) => writing.draw(frame, body, theme, now, waiting, hits),
            Self::Post(posting) => posting.draw(frame, body, theme, now, hits),
            Self::Ideas(ideas) => ideas.draw(frame, body, theme, now, hits),
            Self::Sprint(sprint) => sprint.draw(frame, body, theme, now, hits),
            Self::Agent(starting) => starting.draw(frame, body, theme, now, hits),
            Self::Typed(typed) => typed.draw(frame, body, theme, now, hits),
            // It shows data as a screen does, so the frame draws it like one.
            Self::Form(_) => {}
        }
    }

    /// Whether it was there long enough for a click to be meant for it.
    pub fn takes_answers(&self, now: Timestamp) -> bool {
        match self {
            Self::Question(question) => question.takes_answers(now),
            Self::Choices(choices) => choices.takes_answers(now),
            Self::Address(address) => address.takes_answers(now),
            Self::Menu(menu) => menu.takes_answers(now),
            Self::Story(writing) => writing.takes_answers(now),
            Self::Post(posting) => posting.takes_answers(now),
            Self::Ideas(ideas) => ideas.takes_answers(now),
            Self::Sprint(sprint) => sprint.takes_answers(now),
            Self::Agent(starting) => starting.takes_answers(now),
            Self::Form(form) => form.takes_answers(now),
            Self::Typed(typed) => typed.takes_answers(now),
        }
    }

    pub fn is_restart(&self) -> bool {
        matches!(self, Self::Question(question) if matches!(question.yes, Answer::Restart(_)))
    }

    /// Whether it is the form that a question about its sprint lies on top of. It
    /// is no question of its own.
    pub fn is_sprint_form(&self) -> bool {
        matches!(self, Self::Sprint(_))
    }

    /// Whether it asks about a text that the user has just pasted.
    pub fn is_about_paste(&self) -> bool {
        self.pasted().is_some()
    }

    pub fn pasted(&self) -> Option<&Texts> {
        match self {
            Self::Question(question) => match &question.yes {
                Answer::Paste(texts) => Some(texts),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn is_about_copy_of(&self, session: Uuid) -> bool {
        let is_it = |yes: &Answer| matches!(yes, Answer::Copy(id, _) if *id == session);
        matches!(self, Self::Question(question) if is_it(&question.yes))
    }

    pub fn is_about_form(&self) -> bool {
        let is_it = |yes: &Answer| matches!(yes, Answer::Story(yes) if yes.is_about_form());
        matches!(self, Self::Question(question) if is_it(&question.yes))
    }

    pub fn is_about_story(&self) -> bool {
        match self {
            Self::Question(question) => {
                matches!(
                    question.yes,
                    Answer::Act(..)
                        | Answer::Move(_)
                        | Answer::Story(_)
                        | Answer::Post(_)
                        | Answer::Sprint(_)
                )
            }
            // It knows its account, and nobody wants to lose a text. The others are
            // about GitHub.
            Self::Story(_) | Self::Post(_) | Self::Form(_) | Self::Typed(_) => false,
            Self::Choices(_)
            | Self::Address(_)
            | Self::Menu(_)
            | Self::Ideas(_)
            | Self::Sprint(_)
            | Self::Agent(_) => true,
        }
    }

    /// The same question once more, which keeps the answers.
    fn again(self) -> Self {
        match self {
            Self::Question(question) => Self::Question(question.again()),
            Self::Choices(choices) => Self::Choices(choices.again()),
            other => other,
        }
    }
}

impl App {
    pub(super) fn on_outcome(&mut self, id: u64, outcome: ActionOutcome) {
        let Some(index) = self.sent.iter().position(|sent| sent.id == id) else {
            return self.on_work_outcome(id, outcome);
        };
        let Sent {
            action,
            question,
            is_foreign,
            ..
        } = self.sent.remove(index);
        match outcome {
            ActionOutcome::Done(text) if text.is_empty() => {}
            ActionOutcome::Done(text) => {
                let offer = self.offer_after(id);
                let agent = self.offer_agent(&action).filter(|_| !is_foreign);
                self.messages.inform_with(&text, offer);
                if let Some(story) = agent {
                    self.messages.offer_agent(story);
                }
            }
            ActionOutcome::Replaced { .. } if is_foreign => self.messages.fail(NOT_HERE),
            ActionOutcome::Replaced { key, notice } => self.tell_replaced(&notice, &key),
            // Some of the stories may have moved.
            ActionOutcome::Failed(text) => {
                let offer = self.offer_after(id);
                self.messages.fail_with(&text, offer);
            }
            ActionOutcome::Busy(text) => {
                self.messages.fail(&text);
                self.dialogs.extend(question.map(Dialog::again));
            }
            // Only a deed gets the others.
            ActionOutcome::Made { text, .. }
            | ActionOutcome::Taken { text, .. }
            | ActionOutcome::NeedsTyped { question: text, .. } => self.messages.fail(&text),
            ActionOutcome::Choose { .. }
            | ActionOutcome::NeedsFields(_)
            | ActionOutcome::NeedsConfirmation(_)
                if is_foreign =>
            {
                self.messages.fail(NOT_FOR_THIS_ACCOUNT);
            }
            ActionOutcome::Choose { question, options } => {
                self.ask_to_choose(Choices::way(id, action, &question, options));
            }
            ActionOutcome::NeedsFields(fields) => {
                self.ask_to_choose(Choices::fields(id, action, fields));
            }
            ActionOutcome::NeedsConfirmation(text) => {
                let question = Question::action(&text, id, action);
                self.dialogs.push_back(question.into());
            }
        }
    }

    fn ask_to_choose(&mut self, choices: Option<Choices>) {
        match choices {
            Some(choices) => self.dialogs.push_back(Dialog::Choices(choices)),
            None => self.messages.fail(NO_CHOICE),
        }
    }

    pub(super) fn on_dialog_key(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        match self.dialogs.front_mut() {
            Some(Dialog::Question(_)) => self.on_answer(event, now),
            Some(Dialog::Choices(choices)) => {
                let reaction = choices.on_key(event, now);
                self.on_reaction(reaction)
            }
            Some(Dialog::Address(_)) => {
                if event.code == KeyCode::Esc {
                    self.dialogs.pop_front();
                }
                Vec::new()
            }
            Some(Dialog::Menu(menu)) => match menu.on_key(event, now) {
                Picked::Nothing => Vec::new(),
                Picked::Closed => {
                    self.dialogs.pop_front();
                    Vec::new()
                }
                Picked::Target(target, subject) => {
                    self.dialogs.pop_front();
                    self.on_chosen(target, &subject)
                }
            },
            Some(Dialog::Story(_)) => self.on_story_key(event),
            Some(Dialog::Post(_)) => self.on_post_key(event),
            Some(Dialog::Ideas(ideas)) => {
                let wish = ideas.on_key(event, now);
                self.on_ideas_wish(wish)
            }
            Some(Dialog::Sprint(_)) => self.on_sprint_key(event, now),
            Some(Dialog::Agent(_)) => self.on_agent_key(event, now),
            Some(Dialog::Form(_)) => self.on_form_key(event, now),
            Some(Dialog::Typed(_)) => self.on_typed_key(event, now),
            None => Vec::new(),
        }
    }

    fn on_reaction(&mut self, reaction: Reaction) -> Vec<Effect> {
        match reaction {
            Reaction::Open => Vec::new(),
            Reaction::Cancelled { is_undo } => {
                self.dialogs.pop_front();
                self.messages
                    .inform(if is_undo { STILL_FIRST } else { UNCHANGED });
                Vec::new()
            }
            Reaction::Skipped(id) => self.skip_undo(id),
            Reaction::Answered(id, action) => self.act_again(id, action, false),
        }
    }

    /// Every key except the answers and those for scrolling is ignored. Nothing
    /// counts before the question was drawn. A yes or a skip has to wait for a
    /// moment, and a yes also for the end of the text. A no counts at once, unless
    /// it closes a text of somebody else that is shown only here.
    fn on_answer(&mut self, event: KeyEvent, now: Timestamp) -> Vec<Effect> {
        let Some(Dialog::Question(question)) = self.dialogs.front_mut() else {
            return Vec::new();
        };
        if !question.was_drawn() {
            return Vec::new();
        }
        if let Some(id) = question.undo().filter(|_| is_plain(event, SKIP)) {
            if question.takes_answers(now) {
                return self.skip_undo(id);
            }
            return Vec::new();
        }
        if let Some(doubt) = question.is_not_there(event, now) {
            return self.settle_doubt(doubt, false);
        }
        let yes = is_plain(event, 'y') && question.takes_yes(now);
        let can_say_no = !matches!(question.yes, Answer::Seen(_));
        let is_no = can_say_no && is_plain(event, 'n') || event.code == KeyCode::Esc;
        let no = is_no && question.takes_no(now);
        if !(yes || no) {
            match event.code {
                KeyCode::Down => question.scroll_down(),
                KeyCode::Up => question.scroll_up(),
                _ if is_plain(event, 'j') => question.scroll_down(),
                _ if is_plain(event, 'k') => question.scroll_up(),
                _ => {}
            }
            return Vec::new();
        }
        let shown = question.notice;
        if yes {
            let answer = question.yes.clone();
            // First, or the story would come with the same text again.
            let shown = shown.map(|notice| self.say_shown(notice));
            let settled = self.settle(answer);
            return shown.into_iter().chain(settled).collect();
        }
        if let Answer::Copy(session, _) = question.yes {
            self.panes.may_copy.insert(session, false);
        }
        let refused = match &question.yes {
            Answer::Deed(asked) => Some(asked.id),
            _ => None,
        };
        let keeps_text = matches!(question.yes, Answer::DropText);
        let kept = question.kept_story();
        let kept_post = question.kept_post();
        if let Some(text) = question.after_no {
            self.messages.inform(text);
        }
        self.dialogs.pop_front();
        if let Some(id) = kept {
            self.settle_made(id);
        }
        if let Some(id) = kept_post {
            self.say_where_post_is(id);
        }
        if let Some(id) = refused {
            self.reopen_form(id);
        }
        if keeps_text {
            return self.keep_text();
        }
        let shown = shown.map(|notice| self.say_shown(notice));
        shown.into_iter().collect()
    }

    /// The user has closed the question with this, so the engine needn't keep it any
    /// more. Nobody waits for the answer.
    fn say_shown(&mut self, notice: ToShow) -> Effect {
        self.last_ask += 1;
        let (ask, account) = (self.last_ask, self.account());
        Effect::Send(match notice {
            ToShow::Replaced(notice) => ToEngine::NewStory {
                ask,
                account,
                request: Box::new(StoryRequest::Shown { notice }),
            },
            ToShow::Readers(id) => ToEngine::Post {
                ask,
                account,
                request: Box::new(PostRequest::Shown { id }),
            },
        })
    }

    fn settle(&mut self, answer: Answer) -> Vec<Effect> {
        match answer {
            Answer::Act(id, action) => self.act_again(id, action, true),
            Answer::Move(action) => {
                self.dialogs.pop_front();
                self.dispatch(vec![Effect::act(*action)])
            }
            Answer::Deed(asked) => {
                self.dialogs.pop_front();
                self.send_deed(*asked, Consent::Yes)
            }
            Answer::Quit => self.quit(),
            Answer::OtherLogin(both) => {
                self.dialogs.pop_front();
                let (now, errand) = *both;
                self.go_on_as(&now, errand)
            }
            Answer::DropText => {
                self.dialogs.pop_front();
                self.drop_text()
            }
            Answer::DropWords => {
                self.dialogs.pop_front();
                self.close_form();
                Vec::new()
            }
            Answer::Tell(request) => {
                self.dialogs.pop_front();
                self.ask_works(*request)
            }
            Answer::Seen(doubt) => self.settle_doubt(*doubt, true),
            // By now it would stop more than the user has read.
            Answer::Shutdown(named) if self.sessions_to_lose().has_more_than(&named) => {
                self.dialogs.pop_front();
                self.ask_for_shutdown();
                Vec::new()
            }
            Answer::Restart(named) if self.sessions_to_lose().has_more_than(&named) => {
                self.dialogs.pop_front();
                self.ask_for_restart(self.sessions_to_lose());
                Vec::new()
            }
            Answer::Shutdown(_) => {
                self.dialogs.pop_front();
                vec![Effect::Send(ToEngine::Shutdown)]
            }
            Answer::Restart(_) => self.restart_engine(),
            Answer::Story(yes) => self.on_yes(yes),
            Answer::Post(yes) => self.on_post_yes(yes),
            Answer::Sprint(yes) => self.on_sprint_yes(yes),
            answer => {
                self.dialogs.pop_front();
                self.settle_for_pane(answer)
            }
        }
    }

    /// With the same number, so that the engine knows which question this
    /// answers. Only a yes confirms: a choice says nothing about whose story it is.
    /// The question is kept for the case that the story is busy.
    fn act_again(&mut self, id: u64, action: Action, confirmed: bool) -> Vec<Effect> {
        self.sent.push(Sent {
            question: self.dialogs.pop_front(),
            ..Sent::new(id, action.clone())
        });
        vec![Effect::Send(ToEngine::Act {
            id,
            account: self.account(),
            action,
            confirmed,
        })]
    }

    /// What the engine asks then is about the undo before it. It knows from `id`
    /// which one that is, so nothing has to name the change.
    fn skip_undo(&mut self, id: u64) -> Vec<Effect> {
        self.sent.push(Sent {
            question: self.dialogs.pop_front(),
            ..Sent::new(id, Action::undo(0))
        });
        vec![Effect::Send(ToEngine::Act {
            id,
            account: self.account(),
            action: Action::SkipUndo,
            confirmed: false,
        })]
    }
}
