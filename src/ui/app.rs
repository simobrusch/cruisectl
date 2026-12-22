//! The frame around the screens: what is open, asked, typed and reported.
//!
//! [`App`] does no I/O and reads no clock. Keys and messages go in; effects
//! and a drawn frame come out.

mod engine;
mod frame;
mod header;
mod keys;
mod messages;
mod pauses;
mod questions;

use std::cell::Cell;
use std::collections::VecDeque;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::key::Key;
use super::keymap::KeyMap;
use super::screens::detail::{Detail, Tab};
use super::screens::help::Help;
use super::screens::prompt::{Kind, Prompt};
use super::screens::{self, Page};
use super::theme::Theme;
use crate::domain::{Action, ItemRef, Snapshot};
use crate::protocol::{ActionOutcome, ToEngine, ToUi};
use engine::Engine;
use messages::Messages;
use questions::{Answer, Question};

/// What the caller of [`App`] has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Send(ToEngine),
    /// Close the UI. The engine keeps running.
    Quit,
    /// Start the engine, after stopping it if it still runs, and connect again.
    /// The end of the old connection is not worth an [`App::on_disconnect`],
    /// but tell [`App::on_failed_restart`] if it does not work.
    RestartEngine,
}

impl Effect {
    /// Asks the engine for a change. The ID is always 0 here, because the app
    /// gives every change its own when it sends it.
    pub fn act(action: Action) -> Self {
        Self::Send(ToEngine::Act {
            id: 0,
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
    /// Something could not be sent. It also goes once the engine is there.
    NoEngine,
}

/// What fills the window, apart from its data.
#[derive(Debug, PartialEq)]
pub struct Scene {
    page: usize,
    detail: Option<(ItemRef, Tab)>,
    has_help: bool,
    redraws: usize,
}

/// Keys pressed in a window that is too small to show anything.
#[derive(Default)]
struct Unseen {
    pending: Vec<Key>,
    prompt: Option<Prompt>,
}

pub struct App {
    keymap: KeyMap,
    theme: Theme,
    time_zone: TimeZone,
    demo: bool,
    pages: Vec<Page>,
    /// Index of the open screen in `pages`.
    open: usize,
    /// Lies on top of the open screen, which stays as it is.
    detail: Option<Detail>,
    /// Whether the detail view closed by itself and nobody has seen it yet.
    fell_back: Cell<bool>,
    snapshot: Option<Snapshot>,
    /// Problems that the engine does not know, shown behind its own.
    warnings: Vec<String>,
    engine: Engine,
    /// From the engine's welcome.
    engine_version: String,
    /// Working agents according to the engine's welcome, until its first
    /// snapshot. An older snapshot may be from before a restart.
    busy: Option<usize>,
    /// The keys of an unfinished sequence.
    pending: Vec<Key>,
    prompt: Option<Prompt>,
    /// What was typed in this session, oldest first.
    typed_commands: Vec<String>,
    typed_filters: Vec<String>,
    /// What is typed while the window is too small, where only quitting works.
    unseen: Unseen,
    note: Option<Note>,
    help: Option<Help>,
    questions: VecDeque<Question>,
    messages: Messages,
    /// Actions without a final outcome, by the ID they were sent with.
    sent: Vec<(u64, Action)>,
    last_id: u64,
    /// How often the user asked to draw everything anew.
    redraws: usize,
    /// Whether the last frame had no room for anything but a hint.
    too_small: Cell<bool>,
    /// When the last frame was drawn.
    drawn_at: Cell<Timestamp>,
}

impl App {
    pub fn new(keymap: KeyMap) -> Self {
        Self::with_screens(keymap, screens::all())
    }

    /// With other screens than the usual ones. The first one opens.
    pub fn with_screens(keymap: KeyMap, pages: Vec<Page>) -> Self {
        Self {
            keymap,
            theme: Theme::default(),
            time_zone: TimeZone::UTC,
            demo: false,
            pages,
            open: 0,
            detail: None,
            fell_back: Cell::new(false),
            snapshot: None,
            warnings: Vec::new(),
            engine: Engine::Connected,
            engine_version: String::new(),
            busy: None,
            pending: Vec::new(),
            prompt: None,
            typed_commands: Vec::new(),
            typed_filters: Vec::new(),
            unseen: Unseen::default(),
            note: None,
            help: None,
            questions: VecDeque::new(),
            messages: Messages::default(),
            sent: Vec::new(),
            last_id: 0,
            redraws: 0,
            too_small: Cell::new(false),
            drawn_at: Cell::new(Timestamp::UNIX_EPOCH),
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
            has_help: self.help.is_some(),
            redraws: self.redraws,
        }
    }

    pub fn on_message(&mut self, message: ToUi) {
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
                self.snapshot = Some(*snapshot);
                self.busy = None;
                self.leave_missing_item();
            }
            ToUi::Synced { at } => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.synced_at = Some(at);
                }
            }
            ToUi::Outcome { id, outcome } => self.on_outcome(id, outcome),
            ToUi::Bye => self.on_disconnect(),
        }
    }

    /// Closes the detail view if its item is gone. What is typed there was not
    /// meant for the screen behind it.
    fn leave_missing_item(&mut self) {
        let (Some(detail), Some(snapshot)) = (&mut self.detail, &self.snapshot) else {
            return;
        };
        if let Err(text) = detail.follow(snapshot) {
            self.messages.inform(&text);
            self.detail = None;
            self.fell_back.set(true);
            self.prompt.take_if(|prompt| prompt.kind == Kind::Filter);
        }
    }

    fn on_outcome(&mut self, id: u64, outcome: ActionOutcome) {
        let Some(index) = self.sent.iter().position(|(sent, _)| *sent == id) else {
            return;
        };
        let (_, action) = self.sent.remove(index);
        match outcome {
            ActionOutcome::Done(text) if text.is_empty() => {}
            ActionOutcome::Done(text) => self.messages.inform(&text),
            ActionOutcome::Failed(text) => self.messages.fail(&text),
            ActionOutcome::Choose { question, options } => {
                self.messages.fail(&messages::choose(&question, &options));
            }
            ActionOutcome::NeedsFields(fields) => {
                self.messages.fail(&messages::needs_fields(&fields));
            }
            ActionOutcome::NeedsConfirmation(text) => {
                self.questions
                    .push_back(Question::action(&text, id, action));
            }
        }
    }

    fn settle(&mut self, answer: Answer) -> Vec<Effect> {
        match answer {
            Answer::Act(id, action) => {
                self.sent.push((id, action.clone()));
                vec![Effect::Send(ToEngine::Act {
                    id,
                    action,
                    confirmed: true,
                })]
            }
            Answer::Shutdown => vec![Effect::Send(ToEngine::Shutdown)],
            Answer::Restart => self.restart_engine(),
        }
    }

    /// Gives actions their IDs. Without an engine nothing is sent, and the user
    /// hears why.
    fn dispatch(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        let connected = self.engine == Engine::Connected;
        if !connected && effects.iter().any(|e| matches!(e, Effect::Send(_))) {
            self.note = Some(Note::NoEngine);
        }
        effects
            .into_iter()
            .filter(|effect| connected || !matches!(effect, Effect::Send(_)))
            .map(|effect| match effect {
                Effect::Send(ToEngine::Act {
                    action, confirmed, ..
                }) => {
                    self.last_id += 1;
                    self.sent.push((self.last_id, action.clone()));
                    Effect::Send(ToEngine::Act {
                        id: self.last_id,
                        action,
                        confirmed,
                    })
                }
                other => other,
            })
            .collect()
    }

    fn note_text(&self, note: Note) -> String {
        match (note, self.engine) {
            (Note::HowToQuit, _) => HOW_TO_QUIT.into(),
            (Note::NoEngine, Engine::Starting) => "The engine isn't ready yet.".into(),
            (Note::NoEngine, Engine::OtherVersion) => self.other_version(),
            (Note::NoEngine, _) => {
                let key = self.restart_key();
                format!("The engine isn't running. Press {key} to restart it.")
            }
        }
    }
}
