//! What a program wants besides a change of its view, on its way to the clients.
//! A program can send thousands a second, so they get only a few.

use std::time::Duration;

use tokio::time::Instant;
use uuid::Uuid;

use super::viewers::Viewers;
use crate::protocol::Signal;

/// Between two signals of a kind.
const PAUSE: Duration = Duration::from_millis(500);

/// The newest of each kind, until it is time for it.
#[derive(Default)]
pub struct Signals {
    bell: bool,
    attention: Option<String>,
    /// A text to copy, or that it was too long.
    copy: Option<Signal>,
    /// None before this.
    next: Option<Instant>,
}

impl Signals {
    pub fn add(&mut self, signal: Signal) {
        match signal {
            Signal::Bell => self.bell = true,
            Signal::Attention(text) => self.attention = Some(text),
            Signal::Copy(_) | Signal::CopyTooLong => self.copy = Some(signal),
        }
    }

    fn is_empty(&self) -> bool {
        !self.bell && self.attention.is_none() && self.copy.is_none()
    }

    /// When to pass on what waits.
    pub fn next(&self) -> Option<Instant> {
        self.next.filter(|_| !self.is_empty())
    }

    /// The program has ended, so nothing follows.
    pub fn pass_on_last(&mut self, session: Uuid, viewers: &Viewers) {
        self.next = None;
        self.pass_on(session, viewers, Instant::now());
    }

    pub fn pass_on(&mut self, session: Uuid, viewers: &Viewers, now: Instant) {
        if self.is_empty() || self.next.is_some_and(|next| now < next) {
            return;
        }
        self.next = Some(now + PAUSE);
        if std::mem::take(&mut self.bell) {
            viewers.tell_away(session, |mail| mail.bell = true);
        }
        if let Some(text) = self.attention.take() {
            viewers.tell_all(session, |mail| mail.attention = Some(text.clone()));
        }
        if let Some(copy) = self.copy.take() {
            viewers.tell_leader(session, |mail| mail.copy = Some(copy));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::desk::Desk;
    use super::super::viewers::Client;
    use super::*;
    use crate::protocol::ToUi;
    use crate::terminal::Size;

    const SESSION: Uuid = Uuid::from_u128(1);

    fn looking() -> (Desk, Viewers) {
        let client = Client {
            id: Uuid::from_u128(2),
            desk: Desk::default(),
            colors: Arc::default(),
        };
        let desk = client.desk.clone();
        desk.open(SESSION);
        let mut viewers = Viewers::default();
        viewers.open(client, Size::default());
        (desk, viewers)
    }

    #[test]
    fn a_program_that_never_stops_gets_a_few_signals_through() {
        let (desk, viewers) = looking();
        let mut signals = Signals::default();
        let start = Instant::now();
        let mut told = 0;
        for step in 0..10_000 {
            signals.add(Signal::Bell);
            signals.add(Signal::Attention(step.to_string()));
            let now = start + Duration::from_micros(100) * step;
            signals.pass_on(SESSION, &viewers, now);
            told += std::iter::from_fn(|| desk.take()).count();
        }
        assert_eq!(told, 4, "two of each in a second");
    }

    #[test]
    fn the_newest_text_comes_in_the_end() {
        let (desk, viewers) = looking();
        let mut signals = Signals::default();
        let start = Instant::now();
        let mut texts = Vec::new();
        let mut look = || {
            while let Some(message) = desk.take() {
                let ToUi::Signal {
                    signal: Signal::Attention(text),
                    ..
                } = message
                else {
                    panic!("{message:?}");
                };
                texts.push(text);
            }
        };
        for text in ["one", "two", "three"] {
            signals.add(Signal::Attention(text.into()));
            signals.pass_on(SESSION, &viewers, start);
            look();
        }
        let due = signals.next().expect("something waits");
        signals.pass_on(SESSION, &viewers, due);
        look();

        assert_eq!(texts, ["one", "three"]);
        assert_eq!(signals.next(), None);
    }
}
