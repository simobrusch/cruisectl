//! Writing a new story: the form, what the engine says about it, and the
//! stories that Jira doesn't have yet.

mod ai;
mod answers;
mod saving;
mod unsaved;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use uuid::Uuid;

pub(super) use self::ai::AiStories;
use self::saving::{Carried, Keeping, Offer};
use super::dialogs::Dialog;
use super::hints::{Hint, place};
use super::questions::Question;
use super::shown::Shown;
use super::{App, Effect, Engine, Note};
use crate::domain::{JiraAccount, StoryRequest};
use crate::protocol::ToEngine;
use crate::ui::hits::{Hits, Target};
use crate::ui::screens::new_story::{Form, Wish, draw_frame};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

const LOADING: &str = "Asking Jira what a new story needs...";
const WAITING: &str = "One moment...";
const KEPT: &str = "Kept as a draft. It's in :backlog, or on the board in its sprint.";
const KEPT_IN_LIST: &str = "Kept as a draft. It's in :backlog.";
const NOT_KEPT: &str = "The engine isn't running, so the last words aren't saved. Restart it \
                        with Ctrl+r, or throw the story away with Ctrl+x.";
/// Short enough for a small window.
const UNKNOWN: &str = "It's unclear whether the story was created. Look at the board first.";

/// The box in which a story is written.
#[derive(Debug)]
pub(super) struct Writing {
    /// Whose story it is. It never goes to another account.
    account: Option<JiraAccount>,
    /// `None` until Jira has said what it wants.
    form: Option<Form>,
    /// The question whose answer the user has to wait for.
    waits_for: Option<u64>,
    /// The last save on its way.
    keeping: Option<Keeping>,
    kept_at: Option<Timestamp>,
    /// The versions of the draft that this window knows, the newest last.
    seen: Vec<Uuid>,
    carried: Vec<Carried>,
    offer: Option<Offer>,
    /// Whether there is something new to save, and whether there ever was.
    is_dirty: bool,
    is_typed: bool,
    /// Whether the user knows what is wrong with the text.
    is_agreed: bool,
    shown: Shown,
}

/// A question about a new story that the engine hasn't answered.
#[derive(Debug)]
pub(super) struct Asked {
    ask: u64,
    what: What,
    /// How the user knows the story.
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Page,
    Keep,
    Send,
    /// Sends this story again.
    Anyway(Uuid),
    /// Throws this story away.
    Drop(Uuid),
    /// Rejects a suggestion, or takes that back.
    Idea,
    /// Lets an AI write.
    Ai,
    /// Deletes the story that an AI wrote from this draft.
    Back(Uuid),
    Other,
}

/// What the user said yes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Yes {
    /// Send it in spite of these problems.
    Agree,
    /// The whole team may see it.
    Confirm,
    ThrowAway,
    /// Send this story again, and the whole team may see it.
    CreateAnyway(Uuid),
    /// Throw this story away, with all that belongs to it.
    Drop(Uuid),
    /// What the user's editor left.
    UseText,
    /// The texts of this request may go to the AI program.
    LetAi(u64),
    /// Delete the story that was made from this draft.
    TakeBack(Uuid),
}

impl Writing {
    fn new(account: Option<JiraAccount>, ask: u64, is_typed: bool) -> Self {
        Self {
            account,
            form: None,
            waits_for: Some(ask),
            keeping: None,
            seen: Vec::new(),
            carried: Vec::new(),
            offer: None,
            kept_at: None,
            is_dirty: false,
            is_typed,
            is_agreed: false,
            shown: Shown::default(),
        }
    }

    pub fn takes_answers(&self, now: Timestamp) -> bool {
        self.shown.takes_answers(now)
    }

    pub fn draw(
        &self,
        frame: &mut Frame,
        body: Rect,
        theme: Theme,
        now: Timestamp,
        waiting: usize,
        hits: &Hits,
    ) {
        self.shown.note(now);
        if let Some(form) = &self.form {
            form.draw(frame, body, theme, waiting, hits);
        } else {
            let inside = draw_frame(frame, body, theme, "New story");
            frame.render_widget(LOADING, inside);
            let close = [Hint::new("Esc", "Close", Target::key(KeyCode::Esc))];
            if let Some(row) = inside.rows().next_back() {
                let line: Line = close.iter().flat_map(|hint| hint.draw(theme)).collect();
                frame.render_widget(line, row);
                place(hits, row, &close);
            }
        }
    }

    fn change(&mut self) {
        self.is_dirty = true;
        self.is_typed = true;
        self.is_agreed = false;
    }

    /// Nobody will answer any more. `false` if there is nothing to go on with.
    pub fn lose_engine(&mut self) -> bool {
        self.waits_for = None;
        self.lose_answers();
        self.is_dirty = self.is_typed;
        let form = self.form.as_mut();
        form.map(|form| form.is_alone = true).is_some()
    }
}

impl App {
    /// Starts a new story, for the key and for `:new`.
    pub(super) fn write_story(&mut self) -> Vec<Effect> {
        self.open_form(StoryRequest::Start { sprint: None }, false, "The new story")
    }

    fn open_form(&mut self, request: StoryRequest, is_typed: bool, name: &str) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        let account = self.account();
        let effect = self.ask(account.clone(), request, What::Page, name);
        let writing = Writing::new(account, self.last_ask, is_typed);
        self.dialogs.push_front(Dialog::Story(Box::new(writing)));
        vec![effect]
    }

    fn ask(
        &mut self,
        account: Option<JiraAccount>,
        request: StoryRequest,
        what: What,
        name: &str,
    ) -> Effect {
        self.last_ask += 1;
        self.asked.push(Asked {
            ask: self.last_ask,
            what,
            name: clean(name),
        });
        Effect::Send(ToEngine::NewStory {
            ask: self.last_ask,
            account,
            request: Box::new(request),
        })
    }

    fn writing(&mut self) -> Option<&mut Writing> {
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Story(writing) => Some(&mut **writing),
            _ => None,
        })
    }

    fn close_writing(&mut self) {
        self.dialogs
            .retain(|dialog| !matches!(dialog, Dialog::Story(_)));
    }

    pub(super) fn on_story_key(&mut self, event: KeyEvent) -> Vec<Effect> {
        let Some(writing) = self.writing().filter(|writing| writing.shown.was_drawn()) else {
            return Vec::new();
        };
        let form = writing.form.as_mut();
        let Some(form) = form.filter(|_| writing.waits_for.is_none()) else {
            if event.code == KeyCode::Esc {
                return self.stop_waiting();
            }
            return Vec::new();
        };
        let wish = form.on_key(event);
        self.on_wish(wish)
    }

    /// Closes the form although an answer is on its way.
    fn stop_waiting(&mut self) -> Vec<Effect> {
        // The words before another work type may not be on disk yet.
        let saved = self.keep_now();
        self.close_writing();
        if saved.is_some() {
            self.say_kept();
        }
        saved.into_iter().collect()
    }

    fn say_kept(&mut self) {
        let has_sprints = self.board().has_sprints();
        self.messages
            .inform(if has_sprints { KEPT } else { KEPT_IN_LIST });
    }

    /// A click on a part of the form.
    pub(super) fn on_form(&mut self, click: impl FnOnce(&mut Form) -> Wish) -> Vec<Effect> {
        let writing = self.writing().filter(|writing| writing.waits_for.is_none());
        let wish = writing.and_then(|writing| Some(click(writing.form.as_mut()?)));
        self.on_wish(wish.unwrap_or(Wish::Nothing))
    }

    fn on_wish(&mut self, wish: Wish) -> Vec<Effect> {
        match wish {
            Wish::Restart if self.can_restart() => self.on_restart_key(),
            Wish::Nothing | Wish::Restart => Vec::new(),
            Wish::Keep => {
                self.has_typed();
                Vec::new()
            }
            Wish::Kind(kind) => self.change_kind(kind),
            Wish::Edit(field) => self.edit(field),
            Wish::Send => self.send_story(false),
            Wish::Close => self.leave_story(),
            Wish::Drop => {
                let question = Question::story("Throw this story away?", Yes::ThrowAway);
                self.dialogs.push_front(question.into());
                Vec::new()
            }
        }
    }

    fn has_typed(&mut self) {
        let snapshot = self.snapshot.take();
        if let Some(writing) = self.writing() {
            writing.change();
            if let Some(form) = &mut writing.form {
                form.compare(snapshot.as_ref());
            }
        }
        self.snapshot = snapshot;
    }

    fn change_kind(&mut self, kind: String) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.say_alone();
            return Vec::new();
        }
        let Some((account, id, input)) = self.typed() else {
            return Vec::new();
        };
        let Some(typing) = self.writing().map(Writing::typing) else {
            return Vec::new();
        };
        let request = StoryRequest::Kind {
            id,
            typing,
            input,
            kind,
        };
        let effect = self.ask(account, request, What::Page, "The new story");
        let ask = self.last_ask;
        if let Some(writing) = self.writing() {
            writing.waits_for = Some(ask);
        }
        vec![effect]
    }

    fn typed(&mut self) -> Option<(Option<JiraAccount>, Uuid, crate::domain::StoryInput)> {
        let writing = self.writing()?;
        let form = writing.form.as_ref()?;
        Some((writing.account.clone(), form.id, form.input()))
    }

    fn say_alone(&mut self) {
        if let Some(form) = self.writing().and_then(|writing| writing.form.as_mut()) {
            form.problem = Some(NOT_KEPT.into());
        }
    }

    fn send_story(&mut self, confirmed: bool) -> Vec<Effect> {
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
        let name = input.title.trim().to_string();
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

    /// Closes the form. What was typed stays as a draft.
    fn leave_story(&mut self) -> Vec<Effect> {
        let is_connected = self.engine == Engine::Connected;
        let Some(writing) = self.writing() else {
            return Vec::new();
        };
        if writing.is_dirty && !is_connected {
            self.say_alone();
            return Vec::new();
        }
        if !writing.is_typed {
            return self.throw_away();
        }
        let mistake = writing.form.as_ref().and_then(Form::mistake);
        let saved = self.keep_now();
        self.close_writing();
        self.say_kept();
        if let Some(mistake) = mistake {
            self.messages
                .fail(&format!("One thing wasn't kept: {mistake}"));
        }
        saved.into_iter().collect()
    }

    fn throw_away(&mut self) -> Vec<Effect> {
        let typed = self.typed();
        let seen = self.writing().map(|writing| writing.seen.clone());
        self.close_writing();
        let connected = self.engine == Engine::Connected;
        let Some((account, id, _)) = typed.filter(|_| connected) else {
            return Vec::new();
        };
        vec![self.ask(
            account,
            StoryRequest::Drop {
                id,
                seen,
                confirmed: true,
            },
            What::Other,
            "The story",
        )]
    }

    pub(super) fn on_yes(&mut self, yes: Yes) -> Vec<Effect> {
        self.dialogs.pop_front();
        match yes {
            Yes::ThrowAway => self.throw_away(),
            Yes::Agree => {
                if let Some(writing) = self.writing() {
                    writing.is_agreed = true;
                }
                self.send_story(false)
            }
            Yes::Confirm => self.send_story(true),
            Yes::CreateAnyway(id) => self.create_anyway(id, true),
            Yes::Drop(id) => self.drop_unsaved(id, true),
            Yes::LetAi(ask) => self.on_ai_allowed(ask),
            Yes::TakeBack(id) => self.ask_back(id, true),
            Yes::UseText => {
                self.use_offer();
                Vec::new()
            }
        }
    }
}
