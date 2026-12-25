//! Writing a new story or a change of one: the form, what the engine says about it, and the
//! stories that Jira doesn't have yet.

mod ai;
mod answers;
mod edit;
mod saving;
mod unsaved;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use uuid::Uuid;

pub(super) use self::ai::AiStories;
pub(super) use self::edit::NOT_HERE;
use self::saving::{Carried, Keeping, Offer};
use super::dialogs::Dialog;
use super::hints::{Hint, place};
use super::kept::{GONE, Rest};
use super::questions::Question;
use super::shown::Shown;
use super::{App, Effect, Engine, Note};
use crate::domain::{JiraAccount, StoryInput, StoryKey, StoryRequest};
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
const ON_ITS_WAY: &str = "This story is on its way to Jira.";
/// Short enough for a small window.
const UNKNOWN: &str = "It's unclear whether the story was created. Look at the board first.";

/// The box in which a story is written.
#[derive(Debug)]
pub(super) struct Writing {
    /// Whose story it is. It never goes to another account.
    account: Option<JiraAccount>,
    /// The story of Jira that is edited, `None` for a new one.
    edits: Option<StoryKey>,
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
    /// What Jira has, if the story had no change when the form opened.
    unchanged: Option<StoryInput>,
    /// Whether the user knows what is wrong with the text.
    is_agreed: bool,
    shown: Shown,
}

/// A question about a new story that the engine hasn't answered.
#[derive(Debug)]
pub(super) struct Asked {
    ask: u64,
    /// Whose data the answer is about.
    account: Option<JiraAccount>,
    what: What,
    /// How the user knows the story.
    name: String,
    /// The new story that it saves or sends, or the change.
    draft: Option<Uuid>,
    /// The story of Jira that it is about, `None` for a new one.
    edits: Option<StoryKey>,
    /// What to say once the text is saved, if its form has closed meanwhile.
    kept: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Page,
    Keep,
    Send,
    /// Sends this story again.
    Anyway(Uuid),
    /// Rejects a suggestion, or takes that back.
    Idea,
    /// Lets an AI write.
    Ai,
    /// Deletes the story that an AI wrote from this draft.
    Back(Uuid),
    Other,
}

/// What the user said yes to.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Yes {
    /// Send it in spite of these problems.
    Agree,
    /// The whole team may see it.
    Confirm,
    ThrowAway,
    /// Send this story again, and the whole team may see it.
    CreateAnyway(Uuid),
    /// Throw a story away, with all that the question named.
    Send(Box<StoryRequest>),
    /// What the user's editor left.
    UseText,
    /// Edit this story once more.
    EditAgain(StoryKey),
    /// Go on with the form that is open.
    GoOn,
    /// The texts of this request may go to the AI program.
    LetAi(u64),
    /// Delete the story that was made from this draft.
    TakeBack(Uuid),
}

impl Asked {
    /// Whether the engine still saves the text of a closed form.
    pub fn is_saving(&self) -> bool {
        self.kept.is_some()
    }
}

impl Yes {
    /// Whether it does something with the form that is open.
    pub fn is_about_form(&self) -> bool {
        matches!(
            self,
            Self::Agree | Self::Confirm | Self::ThrowAway | Self::UseText
        )
    }
}

impl Writing {
    fn new(
        account: Option<JiraAccount>,
        edits: Option<StoryKey>,
        ask: u64,
        is_typed: bool,
    ) -> Self {
        Self {
            account,
            edits,
            form: None,
            waits_for: Some(ask),
            keeping: None,
            seen: Vec::new(),
            carried: Vec::new(),
            offer: None,
            kept_at: None,
            is_dirty: false,
            is_typed,
            unchanged: None,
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
            let (title, text) = self.while_loading();
            let inside = draw_frame(frame, body, theme, &title);
            frame.render_widget(text, inside);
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
        let left = self.leave_form_below();
        let account = self.account();
        let edits = match &request {
            StoryRequest::Edit { key } => Some(key.clone()),
            _ => None,
        };
        let effect = self.ask(account.clone(), request, What::Page, name);
        let writing = Writing::new(account, edits, self.last_ask, is_typed);
        self.dialogs.push_front(Dialog::Story(Box::new(writing)));
        left.into_iter().chain([effect]).collect()
    }

    /// A question can come over a form, and its answer can open another story. Only
    /// one form is saved and gets answers, so there is never a second one.
    fn leave_form_below(&mut self) -> Vec<Effect> {
        let Some(writing) = self.writing() else {
            return Vec::new();
        };
        let effects = if writing.waits_for.is_some() {
            self.stop_waiting()
        } else {
            self.leave_story()
        };
        // They would be about the next form.
        self.dialogs.retain(|dialog| !dialog.is_about_form());
        effects
    }

    fn ask(
        &mut self,
        account: Option<JiraAccount>,
        request: StoryRequest,
        what: What,
        name: &str,
    ) -> Effect {
        self.last_ask += 1;
        let (draft, edits) = match &request {
            StoryRequest::Edit { key } => (None, Some(key.clone())),
            StoryRequest::Keep { id, typing, .. } | StoryRequest::Send { id, typing, .. } => {
                (Some(*id), typing.edits.clone())
            }
            _ => (None, None),
        };
        self.asked.push(Asked {
            draft,
            edits,
            ask: self.last_ask,
            account: account.clone(),
            what,
            name: clean(name),
            kept: None,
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
        if saved.is_some() {
            self.close_kept(Rest::OnDisk);
        } else {
            self.close_writing();
        }
        saved.into_iter().collect()
    }

    /// Where the text of the form is, as far as the window knows.
    fn rest_of_open_story(&mut self) -> Rest {
        let open = self.writing().and_then(|writing| {
            let form = writing.form.as_ref()?;
            Some((writing.account.clone(), writing.edits.clone(), form.id))
        });
        open.map_or(Rest::Unknown, |(account, edits, id)| {
            self.rest_of_draft(account.as_ref(), edits.as_ref(), id)
        })
    }

    /// Where the text of a new story is, or that of a change of the story `edits`.
    fn rest_of_draft(
        &self,
        account: Option<&JiraAccount>,
        edits: Option<&StoryKey>,
        id: Uuid,
    ) -> Rest {
        match edits {
            Some(key) => self.rest_of_edit(account, key),
            None => self.rest_of_story(account, id),
        }
    }

    /// Closes the form. If the engine still saves the text, its answer counts, and
    /// else `rest` does.
    fn close_kept(&mut self, rest: Rest) {
        let kept = self.kept_text();
        let is_edit = self.edited_key().is_some();
        let unchanged = self.unchanged_text().filter(|_| rest == Rest::Gone);
        let last = self.writing().and_then(|writing| writing.keeping);
        self.close_writing();
        let mut asked = self.asked.iter_mut();
        let asked = asked.find(|asked| last.is_some_and(|last| last.ask == asked.ask));
        let text = match (asked, rest) {
            (Some(asked), _) => Self::wait_for_save(kept, &mut asked.kept),
            (None, _) => unchanged.unwrap_or_else(|| where_it_is(rest, is_edit, &kept)),
        };
        self.messages.inform(&text);
    }

    /// What to say when a new story stays as a draft.
    fn kept_draft(&self) -> &'static str {
        if self.board().has_sprints() {
            KEPT
        } else {
            KEPT_IN_LIST
        }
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
            Wish::Browse(url) => self.open_edited_page(&url),
            Wish::Close => self.leave_story(),
            Wish::Drop => {
                let text = self.drop_question();
                let question = Question::story(&text, Yes::ThrowAway);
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
            let text = if form.is_edit() {
                edit::NOT_KEPT
            } else {
                NOT_KEPT
            };
            form.problem = Some(text.into());
        }
    }

    /// Closes the form. What was typed stays as a draft.
    fn leave_story(&mut self) -> Vec<Effect> {
        let is_connected = self.engine == Engine::Connected;
        let rest = self.rest_of_open_story();
        let Some(writing) = self.writing() else {
            return Vec::new();
        };
        let is_known = writing.is_dirty || writing.keeping.is_some();
        if writing.is_typed && !is_known {
            writing.is_dirty = rest.needs_save();
        }
        if writing.is_dirty && !is_connected {
            self.say_alone();
            return Vec::new();
        }
        if !writing.is_typed {
            return self.throw_away();
        }
        let mistake = writing.form.as_ref().and_then(Form::mistake);
        let saved = self.keep_now();
        self.close_kept(rest);
        if let Some(mistake) = mistake {
            self.messages
                .fail(&format!("One thing wasn't kept: {mistake}"));
        }
        saved.into_iter().collect()
    }

    fn throw_away(&mut self) -> Vec<Effect> {
        let name = self.edited_key().unwrap_or("The story".into());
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
                known: None,
                texts: Vec::new(),
            },
            What::Other,
            &name,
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
            Yes::Send(request) => self.drop_known(*request),
            Yes::LetAi(ask) => self.on_ai_allowed(ask),
            Yes::TakeBack(id) => self.ask_back(id, true),
            Yes::EditAgain(key) => self.edit_story(&key),
            Yes::GoOn => Vec::new(),
            Yes::UseText => {
                self.use_offer();
                Vec::new()
            }
        }
    }
}

/// What to say about a text whose form is closed. `kept` is for one that waits.
fn where_it_is(rest: Rest, is_edit: bool, kept: &str) -> String {
    let text = match rest {
        Rest::OnItsWay if is_edit => edit::ON_ITS_WAY,
        Rest::OnItsWay => ON_ITS_WAY,
        Rest::InJira | Rest::Gone => GONE,
        Rest::OnDisk | Rest::InMemory | Rest::Unknown => kept,
    };
    text.into()
}
