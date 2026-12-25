//! Tells the engine what of GitHub the user has in front of them. It keeps that
//! newer than the rest, and reads the jobs of a run that ended long ago only then.

use super::{App, Effect, Engine};
use crate::domain::ItemRef;
use crate::protocol::ToEngine;

impl App {
    /// `None` if the engine knows it already, or isn't there.
    pub(super) fn tell_on_screen(&mut self) -> Option<Effect> {
        if self.engine != Engine::Connected {
            return None;
        }
        let place = self.form_place();
        let run = place.run.map(ItemRef::Run);
        let item = run.or_else(|| place.pr.map(ItemRef::Pr));
        if self.on_screen == item {
            return None;
        }
        self.on_screen.clone_from(&item);
        Some(Effect::Send(ToEngine::OnScreen(item)))
    }
}
