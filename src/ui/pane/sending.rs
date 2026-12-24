//! What the user types and pastes, on its way to the program.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::Timestamp;

use super::typing::Fate;
use super::{Pane, Way};
use crate::protocol::{Input, MAX_INPUT, ToEngine};
use crate::terminal::Key;

const TOO_EARLY: &str =
    "The program isn't ready yet, so the last keys were left out. Try again soon.";

/// How much may wait for a program that isn't there yet, in bytes.
const MOST_WAITING: usize = MAX_INPUT;
/// What a key counts for.
const KEY: usize = 64;

impl Pane {
    /// Any key while typing. What comes back goes to the engine.
    pub fn on_key(&mut self, event: KeyEvent, is_exact: bool, now: Timestamp) -> Vec<ToEngine> {
        match self.typing.on_key(event, is_exact, now) {
            Fate::Send(events) => self.send_keys(&events, is_exact),
            Fate::Leave => Vec::new(),
        }
    }

    /// A key while typing, without anyone who could get it. Only the ways out
    /// count, and Esc.
    pub fn on_dead_key(&mut self, event: KeyEvent, is_exact: bool, now: Timestamp) {
        let fate = self.typing.on_key(event, is_exact, now);
        if fate != Fate::Leave && event.code == KeyCode::Esc {
            self.typing.leave();
        }
    }

    pub fn on_release(&mut self, event: KeyEvent, is_exact: bool) -> Vec<ToEngine> {
        let events = self.typing.on_release(event);
        self.send_keys(&events, is_exact)
    }

    /// The way out once more, for the program.
    pub fn takes_back(
        &mut self,
        event: KeyEvent,
        is_exact: bool,
        now: Timestamp,
    ) -> Option<Vec<ToEngine>> {
        let event = self.typing.takes_back(event, now)?;
        Some(self.send_keys(&[event], is_exact))
    }

    fn send_keys(&mut self, events: &[KeyEvent], is_exact: bool) -> Vec<ToEngine> {
        let keys = events
            .iter()
            .filter_map(|event| Key::from_event(*event, is_exact));
        let inputs: Vec<_> = keys.map(Input::Key).collect();
        if !inputs.is_empty() {
            self.resume();
        }
        self.send(inputs)
    }

    /// In the order in which it was typed, also if the engine isn't ready yet.
    pub(super) fn send(&mut self, inputs: Vec<Input>) -> Vec<ToEngine> {
        let session = self.session;
        match self.way {
            Way::Starting(_) | Way::ToOpen => {
                self.keep(inputs);
                Vec::new()
            }
            Way::Open(_) => {
                let inputs = inputs.into_iter();
                inputs
                    .map(|input| ToEngine::Input { session, input })
                    .collect()
            }
            Way::Ended => Vec::new(),
        }
    }

    /// For later. Once something has no room, nothing after it is taken, or a line
    /// would have a gap.
    fn keep(&mut self, inputs: Vec<Input>) {
        let cost = |input: &Input| match input {
            Input::Paste { text, .. } => text.len().max(KEY),
            _ => KEY,
        };
        for input in inputs {
            self.waiting_cost = self.waiting_cost.saturating_add(cost(&input));
            if self.waiting_cost > MOST_WAITING {
                self.waiting_cost = usize::MAX;
                self.notice = Some(TOO_EARLY);
                return;
            }
            self.waiting.push(input);
        }
    }

    /// The key that is held back, before something else than a key.
    pub(super) fn flush(&mut self) -> Vec<ToEngine> {
        let held = self.typing.flush();
        self.send_keys(&held, false)
    }

    /// If the engine wants to ask about it, it names this number.
    pub fn paste(&mut self, number: u64, text: String, confirmed: bool) -> Vec<ToEngine> {
        let mut told = self.flush();
        self.resume();
        told.extend(self.send(vec![Input::Paste {
            number,
            text,
            confirmed,
        }]));
        told
    }

    pub fn forget_way_out(&mut self) {
        self.typing.forget_way_out();
    }

    pub fn begin_typing(&mut self) {
        self.resume();
        self.typing.begin();
    }

    pub fn leave_typing(&mut self) {
        self.typing.leave();
    }
}
