//! What the engine says about terminals.

use uuid::Uuid;

use super::App;
use crate::protocol::ToUi;
use crate::ui::Cmd;
use crate::ui::pane::Pane;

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
                    self.messages.inform(HAS_ENDED);
                }
            }
            ToUi::Refused { session, why } => self.on_refused(session, &why),
            ToUi::AskPaste { session, number } => self.on_ask_paste(session, number),
            ToUi::Signal { session, signal } => self.on_signal(session, signal),
            _ => {}
        }
    }

    fn on_started(&mut self, ask: u64, session: Result<Uuid, String>) {
        let pane = self.panes.open.as_mut().filter(|pane| pane.awaits(ask));
        match (session, pane) {
            (Ok(session), Some(pane)) => {
                pane.has_started(ask, session);
            }
            // The user has left already, and finds it in the list.
            (Ok(_), None) => {}
            (Err(why), pane) => {
                if pane.is_some() {
                    self.panes.end();
                }
                self.messages.fail(&why);
            }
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
        self.panes.end();
        if self.panes.open.is_none() {
            self.open_story(session, Some(Cmd::Tab(3)));
        }
    }

    /// After a snapshot: a terminal that ended with an old engine is over or gone. One
    /// that has just started isn't in the snapshot yet.
    pub(super) fn leave_missing_pane(&mut self) {
        let Some(id) = self.panes.open.as_ref().and_then(Pane::session) else {
            return;
        };
        let state = self.session_name(id).map(|(_, state)| state.is_over());
        let Some(pane) = &mut self.panes.open else {
            return;
        };
        if let Some(is_over) = state {
            pane.is_known = true;
            // The engine that could tell its end is gone.
            if is_over && !pane.has_ended() && pane.has_view() {
                pane.on_end();
                self.messages.inform(HAS_ENDED);
            }
        } else if pane.is_known && !pane.has_ended() {
            self.panes.end();
            self.messages.inform(IS_GONE);
        }
    }
}
