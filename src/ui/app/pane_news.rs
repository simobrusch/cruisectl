//! What the engine says about terminals.

use uuid::Uuid;

use super::App;
use super::panes::LIST;
use crate::protocol::ToUi;
use crate::ui::Cmd;
use crate::ui::pane::{Listed, Pane};
use crate::ui::screens::detail::Detail;

const HAS_ENDED: &str = "The program has ended. Press Esc to go back.";
const IS_GONE: &str = "This terminal ended with the engine.";

impl App {
    /// Messages about sessions. Those about one that isn't open any more come too
    /// late.
    pub(super) fn on_session(&mut self, message: ToUi) {
        match message {
            ToUi::Started { ask, session } => self.on_started(ask, session),
            ToUi::View {
                session,
                whole,
                changes,
            } => {
                if let Some(pane) = self.panes.of(session) {
                    pane.on_view(whole, *changes);
                }
            }
            ToUi::History {
                session,
                before,
                page,
            } => {
                let pane = self.panes.of(session);
                if let Some(text) = pane.and_then(|pane| pane.on_history(before, page)) {
                    self.messages.inform(text);
                }
            }
            ToUi::SessionEnded { session } => {
                if let Some(pane) = self.panes.of(session) {
                    pane.on_end();
                    self.say_ended(session);
                }
            }
            ToUi::Refused { session, why } => self.on_refused(session, &why),
            ToUi::AskPaste { session, number } => self.on_ask_paste(session, number),
            ToUi::Signal { session, signal } => self.on_signal(session, signal),
            _ => {}
        }
    }

    fn on_started(&mut self, ask: u64, session: Result<Uuid, String>) {
        match session {
            // If the user has left already, it is in the list.
            Ok(session) => drop(self.panes.has_started(ask, session)),
            Err(why) => {
                self.panes.has_not_started(ask);
                self.messages.fail(&why);
            }
        }
        self.follow_typing();
    }

    fn say_ended(&mut self, session: Uuid) {
        let is_focused = self.panes.open().is_some_and(|pane| pane.is_of(session));
        if is_focused {
            self.messages.inform(HAS_ENDED);
        } else {
            let text = format!("{} has ended.", self.name_of(session));
            self.messages.inform(&text);
        }
    }

    /// An agent that has no terminal has at least its recorded output.
    fn on_refused(&mut self, session: Uuid, why: &str) {
        self.messages.inform(why);
        let Some(pane) = self.panes.of(session) else {
            return;
        };
        if pane.has_view() {
            // Nobody can open it, but the last text stays.
            if pane.awaits_view() {
                pane.on_end();
            }
            return;
        }
        // What is being typed must not become commands.
        if pane.is_typing() {
            pane.on_end();
            return;
        }
        for pane in self.panes.panes_of(session) {
            match self.output_of(session) {
                Some(detail) => self.put_story(pane, detail),
                None => self.panes.set(self.panes.tabs.show(pane, LIST)),
            }
        }
        self.follow_typing();
    }

    /// Once a session was in a snapshot, a later one without it means that it is
    /// gone.
    pub(super) fn know_panes(&mut self) {
        for id in self.panes.sessions() {
            let is_there = self.session_name(id).is_some();
            if let Some(pane) = self.panes.of(id).filter(|_| is_there) {
                pane.listed = Listed::Yes;
            }
        }
    }

    fn output_of(&self, session: Uuid) -> Option<Detail> {
        self.story_of(session, Some(Cmd::Tab(3)))
    }

    /// The user has left a pane without a program. If it never showed anything,
    /// there may be a recorded output.
    pub(super) fn leave_dead_pane(&mut self) {
        let unseen = self.panes.open().filter(|pane| !pane.has_view());
        let session = unseen.and_then(Pane::session);
        match session.and_then(|session| self.output_of(session)) {
            Some(detail) => self.put_story(self.panes.focused(), detail),
            None => self.show_in_pane(LIST),
        }
    }

    /// After a snapshot: a terminal that ended with an old engine is over or gone. One
    /// that has just started isn't in the snapshot yet.
    pub(super) fn leave_missing_panes(&mut self) {
        for id in self.panes.sessions() {
            let state = self.session_name(id).map(|(_, state)| state.is_over());
            let Some(pane) = self.panes.of(id) else {
                continue;
            };
            if let Some(is_over) = state {
                pane.listed = Listed::Yes;
                // The engine that could tell its end is gone.
                if is_over && !pane.has_ended() && pane.has_view() {
                    pane.on_end();
                    self.say_ended(id);
                }
            } else if pane.listed == Listed::Yes && !pane.has_ended() {
                self.leave_gone(id);
            }
        }
        self.follow_typing();
    }

    fn leave_gone(&mut self, session: Uuid) {
        // What is being typed must not become commands.
        let pane = self.panes.of(session).filter(|pane| pane.is_typing());
        if let Some(pane) = pane {
            pane.on_end();
        } else {
            for pane in self.panes.panes_of(session) {
                self.panes.set(self.panes.tabs.show(pane, LIST));
            }
        }
        self.messages.inform(IS_GONE);
    }
}
