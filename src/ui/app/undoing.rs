//! The offer to undo the latest change. The engine says which one that is, so
//! that the UI never has to guess.

use ratatui::text::Span;

use super::engine::Engine;
use super::{App, Effect, Note};
use crate::domain::Action;
use crate::protocol::UndoOffer;
use crate::ui::Cmd;
use crate::ui::hits::Target;
use crate::ui::text::{clean, fit, width};

const NOTHING_TO_UNDO: &str = "Nothing to undo.";
/// The engine will soon tell whether it can be undone.
const NOT_YET: &str = "A change is still on its way. Try again in a moment.";

impl App {
    /// For the key.
    pub(super) fn undo_latest(&mut self) -> Vec<Effect> {
        if let Some(effects) = self.take_back_story() {
            return effects;
        }
        if let Some(offer) = &self.undo {
            let undo = Action::undo(offer.change);
            return self.dispatch(vec![Effect::act(undo)]);
        }
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
        } else if self.sent.is_empty() {
            self.messages.inform(NOTHING_TO_UNDO);
        } else {
            self.messages.inform(NOT_YET);
        }
        Vec::new()
    }

    /// For a click on an offer. The engine refuses it if there is a newer change.
    pub(super) fn undo_offered(&mut self, offer: &UndoOffer) -> Vec<Effect> {
        let is_other = |now: &UndoOffer| now.change == offer.change && now != offer;
        if self.undo.as_ref().is_some_and(is_other) {
            self.say_changed();
            return Vec::new();
        }
        self.dispatch(vec![Effect::act(Action::undo(offer.change))])
    }

    /// The offer for the message about the action with this number. The latest
    /// change can be an older one, if this action moved nothing.
    pub(super) fn offer_after(&self, id: u64) -> Option<Target> {
        let offer = self.undo.as_ref().filter(|offer| offer.request == id)?;
        Some(Target::Undo(offer.clone()))
    }

    /// What the key would undo now. In a terminal and in the help it undoes
    /// nothing, in the question of an undo it skips that one, and after an AI has
    /// made a story it is about that story.
    pub(super) fn shown_undo(&self) -> Option<&UndoOffer> {
        let is_covered = self.help.is_some()
            || self.dialog().is_some()
            || self.panes.open().is_some()
            || self.awaits_story();
        let is_for_change = !is_covered && !self.has_made_story();
        self.undo.as_ref().filter(|_| is_for_change)
    }

    /// The offer beside a message, in at most `room` columns.
    pub(super) fn draw_undo(&self, offer: &UndoOffer, room: usize) -> Vec<Span<'static>> {
        let key = self.keys_for(Cmd::Undo).map(|key| key + " ");
        let key = key.unwrap_or_default();
        let what = format!("Undo: {}", clean(&offer.what));
        let what = fit(&what, room.saturating_sub(width(&key)));
        vec![Span::styled(key, self.theme.key()), Span::raw(what)]
    }

    /// For the list of what can be done.
    pub(super) fn undo_entry(&self) -> Option<(String, Target)> {
        let offer = self.shown_undo()?;
        let what = format!("Undo: {}", clean(&offer.what));
        let label = match self.keys_for(Cmd::Undo) {
            Some(key) => format!("{what} ({key})"),
            None => what,
        };
        Some((label, Target::Undo(offer.clone())))
    }
}
