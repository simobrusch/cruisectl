//! The connection to the engine: its loss, a restart and its end.

use super::questions::{Question, Running};
use super::{App, Effect, Note};
use crate::domain::Snapshot;
use crate::protocol::{PROTOCOL, ToEngine};
use crate::ui::screens::detail::Detail;

const UNKNOWN_RESULT: &str = "The result of a change is unknown. The next sync will show it.";
const UNKNOWN_DEED: &str = "Nobody knows yet whether this worked. Look at it on GitHub before you \
    send it again.";
const AFRESH: &str = "The demo started afresh, so your changes are gone.";

/// The connection to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Engine {
    Connected,
    Stopped,
    /// A new one is on its way. The old one may have to finish first.
    Starting,
    /// A new one was not ready in time. By now it may be, but only another try
    /// finds it.
    Late,
    /// Connected, but it speaks another protocol and can only be stopped.
    OtherVersion,
}

/// Whether the user knows with which stories agents go on after a start of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WorksNews {
    /// Another window has said so, or this one.
    Known,
    ToTell,
}

impl App {
    /// The engine is gone.
    /// During a restart it only means the old engine, so it is ignored then.
    pub fn on_disconnect(&mut self) {
        if self.engine != Engine::Starting {
            self.lose_engine(Engine::Stopped);
        }
    }

    /// The restart led to a new engine, not back to one that was running.
    pub fn on_new_engine(&mut self) {
        self.on_started_engine();
        if self.demo {
            self.messages.inform(AFRESH);
        }
    }

    /// This window has started the engine.
    pub fn on_started_engine(&mut self) {
        self.works_news = WorksNews::ToTell;
    }

    /// Says once what agents do by themselves after a start of the engine, as soon
    /// as it is known and nothing else is said.
    pub(super) fn tell_works(&mut self) {
        let snapshot = self
            .snapshot
            .as_ref()
            .filter(|_| self.works_news == WorksNews::ToTell);
        let Some(snapshot) = snapshot.filter(|snapshot| snapshot.works.is_some()) else {
            return;
        };
        match snapshot.works_at_start() {
            None => self.works_news = WorksNews::Known,
            Some(text) if !self.messages.has_news() => {
                self.works_news = WorksNews::Known;
                self.messages.inform(&text);
            }
            Some(_) => {}
        }
    }

    /// The engine could not be restarted; `why` is for the user.
    pub fn on_failed_restart(&mut self, why: &str) {
        self.lose_engine(Engine::Stopped);
        self.messages.fail(why);
    }

    /// A new engine isn't ready yet, but goes on starting.
    pub fn on_late_engine(&mut self) {
        self.lose_engine(Engine::Late);
        // The next try finds it running, as if it had been there before.
        self.on_started_engine();
    }

    pub(super) fn on_welcome(&mut self, protocol: u32, version: &str, busy: usize) {
        self.engine = if protocol == PROTOCOL {
            Engine::Connected
        } else {
            Engine::OtherVersion
        };
        self.find_engine();
        self.find_engine_for_post();
        self.undo = None;
        self.on_screen = None;
        self.busy = Some(busy);
        self.engine_version = version.into();
        self.note = self.note.filter(|note| *note != Note::NoEngine);
        if protocol != PROTOCOL || version != env!("CARGO_PKG_VERSION") {
            self.ask_for_restart(Running::Count(busy));
        }
    }

    /// Whatever was asked is lost with the connection, and nobody will say what
    /// became of the changes on their way.
    fn lose_engine(&mut self, engine: Engine) {
        self.engine = engine;
        self.lose_story_answers();
        self.lose_post_answers();
        self.lose_sprint_answers();
        self.lose_agent_answers();
        if self.deeds.iter().any(|asked| asked.is_agreed) {
            self.messages.fail(UNKNOWN_DEED);
        }
        match self.sent.len() {
            0 => {}
            1 => self.messages.fail(UNKNOWN_RESULT),
            many => self.messages.fail(&format!(
                "The results of {many} changes are unknown. The next sync will show them."
            )),
        }
        self.sent.clear();
        self.lose_works();
        self.lose_deeds();
        self.undo = None;
        self.lose_panes();
        let details = self.way.iter_mut().chain(&mut self.detail);
        details.for_each(Detail::forget_questions);
        for shelved in self.panes.stories.values_mut() {
            let details = shelved.way.iter_mut().chain([&mut shelved.detail]);
            details.for_each(Detail::forget_questions);
        }
        self.looks.forget_question();
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.pending.clear();
            snapshot.putting_back.clear();
            snapshot.under_way.clear();
        }
        self.forget_keys();
        self.messages.drop_seen();
    }

    pub(super) fn ask_for_restart(&mut self, running: Running) {
        let mut question = Question::restart(&self.engine_version, running);
        if self.engine == Engine::OtherVersion {
            // The message line says what to do as long as it is there.
            question.after_no = None;
        }
        self.dialogs.push_back(question.into());
    }

    /// For the key: asks first if that would end sessions.
    pub(super) fn on_restart_key(&mut self) -> Vec<Effect> {
        let running = self.sessions_to_lose();
        if self.engine == Engine::OtherVersion && !running.is_empty() {
            // Once, and before what is open.
            self.dialogs.retain(|dialog| !dialog.is_restart());
            self.ask_for_restart(running);
            self.dialogs.rotate_right(1);
            return Vec::new();
        }
        self.restart_engine()
    }

    pub(super) fn restart_engine(&mut self) -> Vec<Effect> {
        self.lose_engine(Engine::Starting);
        vec![Effect::RestartEngine]
    }

    /// `asks` is whether to ask even if nobody is working.
    pub(super) fn shut_down(&mut self, asks: bool) -> Vec<Effect> {
        let shutdown = vec![Effect::Send(ToEngine::Shutdown)];
        if !matches!(self.engine, Engine::Connected | Engine::OtherVersion) {
            return self.dispatch(shutdown);
        }
        if asks || !self.sessions_to_lose().is_empty() || self.works_at_stop().is_some() {
            self.ask_for_shutdown();
            return Vec::new();
        }
        shutdown
    }

    pub(super) fn ask_for_shutdown(&mut self) {
        let question = Question::shutdown(self.sessions_to_lose(), self.works_at_stop());
        self.dialogs.push_back(question.into());
    }

    /// Whether the key for a restart of the engine works.
    pub(super) fn can_restart(&self) -> bool {
        matches!(
            self.engine,
            Engine::Stopped | Engine::Late | Engine::OtherVersion
        )
    }

    /// `first` is what to press before the key.
    pub(super) fn late(&self, first: &str) -> String {
        let key = self.restart_key();
        format!("The engine wasn't ready in time. Press {first}{key} to try again.")
    }

    pub(super) fn other_version(&self) -> String {
        let key = self.restart_key();
        format!("The engine is another version. Restart it with {key}, or quit with :q.")
    }

    fn works_at_stop(&self) -> Option<String> {
        let snapshot = self.snapshot.as_ref().filter(|_| self.busy.is_none());
        snapshot.and_then(Snapshot::works_at_stop)
    }

    /// What the end of the engine would end.
    pub(super) fn sessions_to_lose(&self) -> Running {
        match (self.busy, &self.snapshot) {
            (Some(busy), _) => Running::Count(busy),
            (None, Some(snapshot)) => Running::Names(snapshot.sessions_to_lose()),
            (None, None) => Running::Count(0),
        }
    }
}
