//! The connection to the engine: its loss, a restart and its end.

use super::questions::Question;
use super::{App, Effect, Note};
use crate::domain::SessionState;
use crate::protocol::{PROTOCOL, ToEngine};
use crate::ui::screens::detail::Detail;

const UNKNOWN_RESULT: &str = "The result of a change is unknown. The next sync will show it.";
const AFRESH: &str = "The demo started afresh, so your changes are gone.";

/// The connection to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Engine {
    Connected,
    Stopped,
    /// A new one is on its way. The old one may have to finish first.
    Starting,
    /// Connected, but it speaks another protocol and can only be stopped.
    OtherVersion,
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
        if self.demo {
            self.messages.inform(AFRESH);
        }
    }

    /// The engine could not be restarted; `why` is for the user.
    pub fn on_failed_restart(&mut self, why: &str) {
        self.lose_engine(Engine::Stopped);
        self.messages.fail(why);
    }

    pub(super) fn on_welcome(&mut self, protocol: u32, version: &str, busy: usize) {
        self.engine = if protocol == PROTOCOL {
            Engine::Connected
        } else {
            Engine::OtherVersion
        };
        self.busy = Some(busy);
        self.engine_version = version.into();
        self.note = self.note.filter(|note| *note != Note::NoEngine);
        if protocol != PROTOCOL || version != env!("CARGO_PKG_VERSION") {
            self.ask_for_restart(busy);
        }
    }

    /// Whatever was asked is lost with the connection, and nobody will say what
    /// became of the changes on their way.
    fn lose_engine(&mut self, engine: Engine) {
        self.engine = engine;
        self.dialogs.clear();
        match self.sent.len() {
            0 => {}
            1 => self.messages.fail(UNKNOWN_RESULT),
            many => self.messages.fail(&format!(
                "The results of {many} changes are unknown. The next sync will show them."
            )),
        }
        self.sent.clear();
        let details = self.way.iter_mut().chain(&mut self.detail);
        for reading in details.filter_map(Detail::reading_mut) {
            reading.forget_question();
        }
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.pending.clear();
            snapshot.putting_back.clear();
        }
        self.pending.clear();
        self.messages.drop_seen();
    }

    pub(super) fn ask_for_restart(&mut self, busy: usize) {
        let mut question = Question::restart(&self.engine_version, busy);
        if self.engine == Engine::OtherVersion {
            // The message line says what to do as long as it is there.
            question.after_no = None;
        }
        self.dialogs.push_back(question.into());
    }

    /// For the key: asks first if that would stop working agents.
    pub(super) fn on_restart_key(&mut self) -> Vec<Effect> {
        let busy = self.agents_to_lose();
        if self.engine == Engine::OtherVersion && busy > 0 {
            self.ask_for_restart(busy);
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
        if asks || self.agents_to_lose() > 0 {
            self.ask_for_shutdown();
            return Vec::new();
        }
        shutdown
    }

    pub(super) fn ask_for_shutdown(&mut self) {
        let question = Question::shutdown(self.agents_to_lose());
        self.dialogs.push_back(question.into());
    }

    /// Whether the key for a restart of the engine works.
    pub(super) fn can_restart(&self) -> bool {
        matches!(self.engine, Engine::Stopped | Engine::OtherVersion)
    }

    pub(super) fn other_version(&self) -> String {
        let key = self.restart_key();
        format!("The engine is another version. Restart it with {key}, or quit with :q.")
    }

    /// The working agents that the end of the engine would stop.
    pub(super) fn agents_to_lose(&self) -> usize {
        // Those of a demo are made up.
        if self.demo {
            return 0;
        }
        let sessions = self.snapshot.iter().flat_map(|s| &s.sessions);
        let working = sessions.filter(|session| session.state == SessionState::Working);
        self.busy.unwrap_or_else(|| working.count())
    }
}
