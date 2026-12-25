//! Pasting into terminals: one, or all that get the keys.

use uuid::Uuid;

use super::dialogs::Dialog;
use super::pane_input::{DEAD, sent};
use super::pasted::Texts;
use super::questions::Question;
use super::terminals::NEW_SHELL;
use super::{App, Effect, Engine};
use crate::protocol::MAX_INPUT;
use crate::terminal::{Modes, Paste, encode_paste};
use crate::ui::Cmd;
use crate::ui::hits::Target;

const TOO_LONG: &str = "This text is too long to paste. Put it into a file instead.";
const NOT_PASTED: &str = "A text was not pasted. Please paste it again.";
const NOT_IN_LIST: &str = "a session that is not in the list";

impl App {
    pub(super) fn paste_into_pane(&mut self, text: &str) -> Vec<Effect> {
        if self.is_pane_dead() {
            self.messages.inform(DEAD);
            return Vec::new();
        }
        if text.len() > MAX_INPUT {
            self.messages.fail(TOO_LONG);
            return Vec::new();
        }
        self.check_together();
        let recipients = self.panes.recipients();
        let mut asks = false;
        for modes in self.modes_of(&recipients) {
            match encode_paste(text, modes) {
                Paste::Ready(_) => {}
                Paste::AskFirst(_) => asks = true,
                Paste::TooLong => {
                    self.messages.fail(TOO_LONG);
                    return Vec::new();
                }
            }
        }
        if asks {
            self.ask_to_paste(Texts::new(text, recipients));
            return Vec::new();
        }
        let number = self.panes.pasted.add(text, recipients);
        sent(self.with_recipients(|pane| pane.paste(number, text.into(), false)))
    }

    /// Of a shell that is starting, too.
    fn modes_of(&mut self, recipients: &[Uuid]) -> Vec<Modes> {
        if recipients.is_empty() {
            let own = self.panes.open().map(|pane| pane.view().modes);
            return own.into_iter().collect();
        }
        let modes = recipients.iter();
        let modes = modes.filter_map(|id| Some(self.panes.of(*id)?.view().modes));
        modes.collect()
    }

    /// The user has just pasted, so this comes before other questions, but
    /// after those about texts from before.
    fn ask_to_paste(&mut self, texts: Texts) {
        let names = self.names_for(&texts);
        let dialogs = self.dialogs.iter();
        let place = dialogs.take_while(|x| x.is_about_paste()).count();
        let question = Question::paste(texts, &names);
        self.dialogs.insert(place, question.into());
    }

    /// Who the question has to name: everybody, unless there is only one pane.
    pub(super) fn names_for(&self, texts: &Texts) -> Vec<String> {
        if self.panes.is_alone() {
            return Vec::new();
        }
        if texts.sessions.is_empty() {
            return vec![NEW_SHELL.into()];
        }
        let sessions = texts.sessions.iter();
        let name = |id: &Uuid| self.current_name(*id);
        sessions
            .map(|id| name(id).unwrap_or_else(|| NOT_IN_LIST.into()))
            .collect()
    }

    /// The program has changed what it wants since the text was on its way. If
    /// several ask about the same text, there is one question for all.
    pub(super) fn on_ask_paste(&mut self, session: Uuid, number: u64) {
        let in_view = self.panes.in_view();
        let is_seen = in_view.iter().any(|(id, _)| *id == session);
        let text = self.panes.pasted.take(number, session);
        // A question about something else comes too late to matter.
        if text.is_none() && !is_seen {
            return;
        }
        let Some(text) = text.filter(|_| is_seen) else {
            return self.messages.fail(NOT_PASTED);
        };
        let mut texts = Texts {
            number: Some(number),
            ..Texts::new(&text, Vec::new())
        };
        let is_it = |x: &Dialog| x.pasted().is_some_and(|x| x.number == Some(number));
        if let Some(place) = self.dialogs.iter().position(is_it) {
            let old = self.dialogs.remove(place);
            let old = old.as_ref().and_then(Dialog::pasted);
            texts.sessions = old.map_or(Vec::new(), |old| old.sessions.clone());
        }
        if !texts.sessions.contains(&session) {
            texts.sessions.push(session);
        }
        self.ask_to_paste(texts);
    }

    /// Only for those that the question has named, and that are still there.
    pub(super) fn paste_confirmed(&mut self, texts: &Texts) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.messages.inform(DEAD);
            return Vec::new();
        }
        let text = &texts.text;
        if texts.sessions.is_empty() {
            let starting = self.panes.open_mut();
            let told = starting.map(|pane| pane.paste(0, text.clone(), true));
            return sent(told.unwrap_or_default());
        }
        let in_view = self.panes.in_view();
        let (there, gone): (Vec<Uuid>, Vec<Uuid>) = texts.sessions.iter().partition(|id| {
            let runs = self.panes.of(**id).is_some_and(|x| !x.has_ended());
            runs && in_view.iter().any(|(other, _)| other == *id)
        });
        if let Some(id) = gone.first() {
            let name = self.name_of(*id);
            let text = format!("{name} is out of view or has ended, so it got no text.");
            self.messages.fail(&text);
        }
        let mut told = Vec::new();
        for session in there {
            let pane = self.panes.of(session);
            told.extend(
                pane.map(|x| x.paste(0, text.clone(), true))
                    .unwrap_or_default(),
            );
        }
        sent(told)
    }

    pub(super) fn say_how_to_paste(&mut self) {
        let Some(keys) = self.keys_for(Cmd::Type) else {
            return;
        };
        let text = format!("Press {keys} to type in the terminal, and then paste again.");
        let offer = Some(Target::Cmd(Cmd::Type));
        self.messages.inform_with(&text, offer);
    }
}
