//! The frame around the screens: what is open, asked, typed and reported.
//!
//! [`App`] does no I/O and reads no clock. Keys and messages go in; effects
//! and a drawn frame come out.

mod account;
mod address;
mod before;
mod choices;
mod commands;
mod count;
mod deeds;
mod dialogs;
mod dragging;
mod engine;
mod frame;
mod header;
pub(in crate::ui) mod hints;
mod ideas;
mod kept;
mod kept_panes;
mod keys;
mod menu;
mod messages;
mod mouse;
mod names;
mod new_story;
mod on_screen;
mod pane_frame;
mod pane_input;
mod pane_news;
mod pane_notes;
mod pane_questions;
mod panes;
mod pasted;
mod pasting;
mod pauses;
mod posts;
mod questions;
mod reading;
mod right_click;
mod shown;
mod split;
mod split_frame;
mod split_hints;
mod split_mouse;
mod split_stories;
mod sprints;
mod start_agent;
mod subject;
mod terminals;
mod together;
mod typed;
mod undoing;
mod way;
mod works;

pub(super) use choices::list::List;
pub(super) use hints::{Hint, place};
pub use panes::Outer;
pub(super) use posts::{unsent_heading, unsent_stage};
pub(super) use questions::{AROUND, draw_box};

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use ratatui::layout::Rect;

use super::hits::Hits;
use super::key::Key;
use super::keymap::KeyMap;
use super::screens::detail::{Detail, Tab};
use super::screens::help::Help;
use super::screens::looks::Looks;
use super::screens::prompt::{Kind, Prompt};
use super::screens::{self, Page};
use super::theme::Theme;
use super::unsaved::among_others;
use super::{Cmd, ScreenId};
use crate::domain::{Action, ItemRef, Snapshot};
use crate::protocol::{ToEngine, ToUi, UndoOffer};
use crate::story_draft::{EditedPost, EditedText};
use deeds::{Asked, Offer, OpenForm};
use dialogs::{Dialog, Sent};
use engine::{Engine, WorksNews};
use messages::Messages;
use mouse::Click;
use names::Names;
use panes::Panes;
use split_frame::Part;
use subject::Seen;

/// What the caller of [`App`] has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Send(ToEngine),
    /// Close the UI. The engine keeps running.
    Quit,
    /// Start the engine, after stopping it if it still runs, and connect again.
    /// The end of the old connection is not worth an [`App::on_disconnect`],
    /// but tell [`App::on_failed_restart`] if it does not work, or
    /// [`App::on_late_engine`] if it isn't ready yet.
    RestartEngine,
    /// Open this address in the browser. It is safe to do so. Tell
    /// [`App::on_no_browser`] if there is none.
    Browse(String),
    /// Let the user change this text in an editor of their own, and tell
    /// [`App::on_edited`] what became of it.
    Edit(Box<EditedText>),
    /// The same for a comment.
    EditPost(Box<EditedPost>),
    /// The same for a text that is nowhere on disk. Tell
    /// [`App::on_edited_text`].
    EditText(String),
    /// Put this into the clipboard. The user wants it or has agreed.
    Copy(String),
    /// Keep this arrangement of panes for the next time, see
    /// [`App::with_kept_panes`]. Only the last one counts.
    KeepPanes(String),
}

impl Effect {
    /// Asks the engine for a change. The ID and the account are not yet known
    /// here: the app fills them in when it sends the change.
    pub fn act(action: Action) -> Self {
        Self::Send(ToEngine::Act {
            id: 0,
            account: None,
            action,
            confirmed: false,
        })
    }
}

const HOW_TO_QUIT: &str = "Type :q to quit.";

/// A hint about the last key. It goes with the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Note {
    HowToQuit,
    /// Quitting would lose a text, and there is no room to ask.
    QuitAgain,
    /// Something could not be sent. It also goes once the engine is there.
    NoEngine,
}

/// What fills the window, apart from its data.
#[derive(Debug, PartialEq)]
pub struct Scene {
    page: usize,
    detail: Option<(ItemRef, Tab)>,
    /// Only on the screen of the agents.
    panes: Option<Vec<Part>>,
    has_help: bool,
    redraws: usize,
}

/// Keys pressed in a window that is too small to show anything.
#[derive(Default)]
struct Unseen {
    pending: Vec<Key>,
    prompt: Option<Prompt>,
    /// Whether the user knows that quitting now can lose a text.
    was_warned: bool,
}

pub struct App {
    keymap: KeyMap,
    theme: Theme,
    time_zone: TimeZone,
    demo: bool,
    mouse: bool,
    pages: Vec<Page>,
    /// Index of the open screen in `pages`.
    open: usize,
    /// Lies on top of the open screen, which stays as it is.
    detail: Option<Detail>,
    /// What the screen of the agents shows: terminals and stories side by side.
    panes: Panes,
    names: Names,
    /// The stories whose links led to the open one, oldest first.
    way: Vec<Detail>,
    /// Whether the detail view closed by itself and nobody has seen it yet.
    fell_back: Cell<bool>,
    snapshot: Option<Snapshot>,
    /// Problems that the engine does not know, shown behind its own.
    warnings: Vec<String>,
    engine: Engine,
    /// From the engine's welcome.
    engine_version: String,
    /// Running sessions according to the engine's welcome, until its first
    /// snapshot. An older snapshot may be from before a restart.
    busy: Option<usize>,
    /// The keys of an unfinished sequence.
    pending: Vec<Key>,
    /// The number typed before a key.
    count: Option<usize>,
    prompt: Option<Prompt>,
    /// What was typed in this session, oldest first.
    typed_commands: Vec<String>,
    typed_filters: Vec<String>,
    /// What is typed while the window is too small, where only quitting works.
    unseen: Unseen,
    note: Option<Note>,
    help: Option<Help>,
    /// The first one is open.
    dialogs: VecDeque<Dialog>,
    messages: Messages,
    /// Actions without a final outcome, by the ID they were sent with.
    sent: Vec<Sent>,
    /// The same for what the user does on GitHub.
    deeds: Vec<Asked>,
    /// Forms that the user closed while an answer was on its way.
    aside: Vec<OpenForm>,
    /// What can follow the deeds that were done.
    offers: Vec<Offer>,
    /// What a deed has just made. It opens once the snapshot has it, if the user
    /// does nothing else before that.
    made: Option<ItemRef>,
    /// Whether the user has heard of the texts from before.
    told_texts: bool,
    last_id: u64,
    /// The latest change that can be undone, as the engine says.
    undo: Option<UndoOffer>,
    /// The number of the last question about a story or something on GitHub.
    last_ask: u64,
    /// What this engine knows to be in front of the user.
    on_screen: Option<ItemRef>,
    /// How many drafts of other accounts the user has heard of.
    elsewhere: usize,
    works_news: WorksNews,
    /// What the engine hasn't answered about works of agents.
    works_asked: Vec<works::Asked>,
    /// What the engine hasn't answered about new stories.
    asked: Vec<new_story::Asked>,
    /// What it hasn't answered about sprints.
    sprints_asked: Vec<sprints::Asked>,
    agents: start_agent::Agents,
    /// What the screens show from GitHub. The detail view has its own.
    looks: Looks,
    ai: new_story::AiStories,
    posts: posts::Posts,
    /// The host name of Jira.
    site: Option<String>,
    /// How often the user asked to draw everything anew.
    redraws: usize,
    /// Whether the last frame had no room for anything but a hint.
    too_small: Cell<bool>,
    /// Where a message of several rows lies over what else is there.
    covered: Cell<Rect>,
    /// When the last frame was drawn.
    drawn_at: Cell<Timestamp>,
    /// The frame before it, for clicks that were meant for that one.
    before: RefCell<Option<before::Before>>,
    /// What the last frame offers for a click, and what it was about.
    hits: Hits,
    seen: RefCell<Option<Seen>>,
    /// When this window first looked at the clock.
    started: Option<Timestamp>,
    /// How many snapshots have come.
    snapshots: u64,
    /// The last click, for a second one.
    last_click: Option<Click>,
    carry: Option<dragging::Carry>,
    /// The last command that a click ran and that should not run twice.
    last_run: Option<(Cmd, Timestamp)>,
}

impl App {
    pub fn new(keymap: KeyMap) -> Self {
        Self::with_screens(keymap, screens::all())
    }

    /// With other screens than the usual ones. The first one opens.
    pub fn with_screens(keymap: KeyMap, pages: Vec<Page>) -> Self {
        let mut panes = Panes::default();
        panes.is_shown = pages.first().is_some_and(|x| x.id == ScreenId::Agents);
        Self {
            keymap,
            theme: Theme::default(),
            time_zone: TimeZone::UTC,
            demo: false,
            mouse: true,
            pages,
            open: 0,
            detail: None,
            panes,
            names: Names::default(),
            way: Vec::new(),
            fell_back: Cell::new(false),
            snapshot: None,
            warnings: Vec::new(),
            engine: Engine::Connected,
            engine_version: String::new(),
            busy: None,
            pending: Vec::new(),
            count: None,
            prompt: None,
            typed_commands: Vec::new(),
            typed_filters: Vec::new(),
            unseen: Unseen::default(),
            note: None,
            help: None,
            dialogs: VecDeque::new(),
            messages: Messages::default(),
            sent: Vec::new(),
            deeds: Vec::new(),
            aside: Vec::new(),
            offers: Vec::new(),
            made: None,
            told_texts: false,
            last_id: 0,
            undo: None,
            last_ask: 0,
            on_screen: None,
            elsewhere: 0,
            works_news: WorksNews::Known,
            works_asked: Vec::new(),
            asked: Vec::new(),
            sprints_asked: Vec::new(),
            agents: start_agent::Agents::default(),
            looks: Looks::default(),
            ai: new_story::AiStories::default(),
            posts: posts::Posts::default(),
            site: None,
            redraws: 0,
            too_small: Cell::new(false),
            covered: Cell::new(Rect::ZERO),
            drawn_at: Cell::new(Timestamp::UNIX_EPOCH),
            before: RefCell::new(None),
            hits: Hits::default(),
            seen: RefCell::new(None),
            started: None,
            snapshots: 0,
            last_click: None,
            carry: None,
            last_run: None,
        }
    }

    #[must_use]
    pub fn with_theme(self, theme: Theme) -> Self {
        Self { theme, ..self }
    }

    /// Whether all the data is made up, so that nobody minds losing it.
    #[must_use]
    pub fn for_demo(self, demo: bool) -> Self {
        Self { demo, ..self }
    }

    /// Whether the terminal sends clicks, which then can't select text there.
    #[must_use]
    pub fn with_mouse(self, mouse: bool) -> Self {
        Self { mouse, ..self }
    }

    pub fn uses_mouse(&self) -> bool {
        self.mouse
    }

    /// For dates and times of day; without it they are in UTC.
    #[must_use]
    pub fn with_time_zone(self, time_zone: TimeZone) -> Self {
        Self { time_zone, ..self }
    }

    /// What is wrong with the settings. Each line is also shown once at the start.
    #[must_use]
    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        for warning in &warnings {
            self.messages.fail(warning);
        }
        Self { warnings, ..self }
    }

    /// When this changes, draw the whole window anew.
    pub fn scene(&self) -> Scene {
        Scene {
            page: self.open,
            detail: self.detail.as_ref().map(Detail::scene),
            panes: self.parts(),
            has_help: self.help.is_some(),
            redraws: self.redraws,
        }
    }

    pub fn on_message(&mut self, message: ToUi) {
        // The others say themselves whether something else is there now.
        if matches!(
            message,
            ToUi::Welcome { .. } | ToUi::Snapshot(_) | ToUi::Bye
        ) {
            self.last_click = None;
        }
        match message {
            ToUi::Welcome {
                protocol,
                version,
                busy,
            } => self.on_welcome(protocol, &version, busy),
            // The connection keeps the order, so the last one is the newest.
            // Revisions cannot tell, as they may start again with the engine.
            ToUi::Snapshot(mut snapshot) => {
                snapshot.problems.extend(self.warnings.iter().cloned());
                let before = self.snapshot.as_ref();
                if before.is_some_and(|before| snapshot.has_other_owner(before)) {
                    self.put_story_back();
                    self.forget_account();
                    self.elsewhere = 0;
                }
                let snapshot = among_others(*snapshot);
                self.names.follow(&snapshot);
                self.snapshot = Some(snapshot);
                self.snapshots += 1;
                self.busy = None;
                self.leave_missing_item();
                self.follow_unsaved();
                self.follow_agent_story();
                self.follow_works();
                self.close_saved_ideas();
                self.tell_elsewhere();
                self.follow_stories();
                self.tell_unsent();
                self.tell_works();
                self.leave_missing_panes();
                self.follow_notes();
                self.follow_story_held();
                self.follow_session_held();
                self.follow_names();
                self.follow_deeds();
            }
            ToUi::Synced(ages) => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.take_ages(&ages);
                }
                self.follow_stories();
            }
            ToUi::Outcome { id, outcome } => {
                let before = self.dialogs.len();
                self.on_outcome(id, outcome);
                if self.dialogs.len() != before {
                    self.last_click = None;
                }
            }
            ToUi::CanUndo(offer) => self.undo = offer,
            ToUi::NewStory { ask, answer } => {
                self.last_click = None;
                self.on_story_answer(ask, answer);
            }
            ToUi::Post { ask, answer } => {
                self.last_click = None;
                self.on_post_answer(ask, answer);
            }
            ToUi::Sprint { ask, answer } => {
                self.last_click = None;
                self.on_sprint_answer(ask, *answer);
            }
            ToUi::Agent { ask, answer } => {
                self.last_click = None;
                self.on_agent_answer(ask, *answer);
            }
            ToUi::Details { ask, key, answer } => self.on_details(ask, &key, answer),
            ToUi::Draft { ask, answer } => self.on_draft(ask, &answer),
            ToUi::Look { ask, answer, .. } => self.on_look(ask, answer),
            ToUi::Bye => self.on_disconnect(),
            message => self.on_session(message),
        }
    }

    /// Closes the detail view if its item is gone. What is typed there was not
    /// meant for the screen behind it.
    fn leave_missing_item(&mut self) {
        let (Some(detail), Some(snapshot)) = (&mut self.detail, &self.snapshot) else {
            return;
        };
        if let Err(text) = detail.follow(snapshot) {
            self.close_detail(&text);
            self.follow_story();
        }
    }

    fn close_detail(&mut self, why: &str) {
        self.messages.inform(why);
        self.leave_stories();
        self.fell_back.set(true);
        self.prompt.take_if(|prompt| prompt.kind == Kind::Filter);
    }

    /// Gives actions their IDs. Without an engine nothing is sent, and the user
    /// hears why.
    fn dispatch(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        let connected = self.engine == Engine::Connected;
        let account = self.account();
        let acts = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Act { .. }));
        if connected && effects.iter().any(acts) {
            self.forget_made();
        }
        if !connected && effects.iter().any(|e| matches!(e, Effect::Send(_))) {
            self.note = Some(Note::NoEngine);
        }
        effects
            .into_iter()
            .filter(|effect| connected || !matches!(effect, Effect::Send(_)))
            .filter_map(|effect| match effect {
                Effect::Send(ToEngine::Work { request, .. }) => self.number_work(*request),
                Effect::Send(ToEngine::Act {
                    action, confirmed, ..
                }) => {
                    self.last_id += 1;
                    self.sent.push(Sent::new(self.last_id, action.clone()));
                    Some(Effect::Send(ToEngine::Act {
                        id: self.last_id,
                        account: account.clone(),
                        action,
                        confirmed,
                    }))
                }
                other => Some(other),
            })
            .collect()
    }

    fn note_text(&self, note: Note) -> String {
        match (note, self.engine) {
            (Note::HowToQuit, _) => HOW_TO_QUIT.into(),
            (Note::QuitAgain, _) => "Type :q again to quit: a text is on its way.".into(),
            (Note::NoEngine, Engine::Starting) => "The engine isn't ready yet.".into(),
            (Note::NoEngine, Engine::Late) => self.late(""),
            (Note::NoEngine, Engine::OtherVersion) => self.other_version(),
            (Note::NoEngine, _) => {
                let key = self.restart_key();
                format!("The engine isn't running. Press {key} to restart it.")
            }
        }
    }
}
