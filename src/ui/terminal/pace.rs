//! When to draw: at once after everything that the user does, but not more
//! often than anyone can see while programs write.

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use crossterm::event::{Event, MouseEventKind};

use super::{Input, REDRAW};
use crate::ui::app::App;
use crate::ui::inbox::Receiver;

/// Thirty frames a second.
const FRAME: Duration = Duration::from_millis(33);
/// How often to look whether a list scrolls on under a resting pointer.
const SCROLL: Duration = Duration::from_millis(50);

#[derive(Debug, Default)]
pub struct Pace {
    /// The last drawing.
    last: Option<Instant>,
    /// Whether the user has done something that a program may answer.
    awaits_answer: bool,
    /// Whether something has changed that no message of the engine caused. A
    /// program can cause any number of those.
    is_urgent: bool,
}

impl Pace {
    pub fn note(&mut self, input: &Input) {
        if matches!(input, Input::Message(_)) {
            // The user waits for what the last key does.
            self.is_urgent |= std::mem::take(&mut self.awaits_answer);
        } else {
            self.is_urgent = true;
            self.awaits_answer |= matches!(input, Input::Terminal(..));
        }
    }

    pub fn has_drawn(&mut self, now: Instant) {
        self.last = Some(now);
        self.is_urgent = false;
    }

    /// How long more changes can come before the next drawing, if any.
    pub fn rest(&self, now: Instant) -> Option<Duration> {
        let next = self.last.filter(|_| !self.is_urgent)? + FRAME;
        next.checked_duration_since(now).filter(|x| !x.is_zero())
    }
}

/// Waits for something to do, until it is time to draw again.
pub fn next(app: &App, inputs: &Receiver) -> Result<Input, RecvTimeoutError> {
    let rest = if app.is_scrolling() { SCROLL } else { REDRAW };
    let end = Instant::now() + rest;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let input = inputs.recv_timeout(left)?;
        if !is_idle(app, &input) {
            return Ok(input);
        }
        // More may wait already, and then nobody would look at the time.
        if left.is_zero() {
            return Err(RecvTimeoutError::Timeout);
        }
    }
}

/// Whether nothing comes of it: some terminals report every move of the mouse.
fn is_idle(app: &App, input: &Input) -> bool {
    let Input::Terminal(Event::Mouse(event), _) = input else {
        return false;
    };
    match event.kind {
        MouseEventKind::Moved => true,
        MouseEventKind::Drag(_) | MouseEventKind::Up(_) => !app.wants_drags(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent};
    use jiff::Timestamp;
    use uuid::Uuid;

    use super::*;
    use crate::protocol::{Signal, ToUi};
    use crate::terminal::{Changes, Page};

    fn view() -> Input {
        Input::Message(ToUi::View {
            session: Uuid::nil(),
            whole: false,
            changes: Box::<Changes>::default(),
        })
    }

    fn key() -> Input {
        let event = Event::Key(KeyEvent::from(KeyCode::Enter));
        Input::Terminal(event, Timestamp::UNIX_EPOCH)
    }

    #[test]
    fn a_flood_gets_thirty_frames_a_second() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert_eq!(pace.rest(start), None, "the first one at once");
        pace.has_drawn(start);
        pace.note(&view());

        assert_eq!(pace.rest(start), Some(FRAME));
        let later = start + Duration::from_millis(20);
        assert_eq!(pace.rest(later), Some(Duration::from_millis(13)));
        assert_eq!(pace.rest(start + FRAME), None);
    }

    /// Else a program with a loop of bells would have us draw all the time.
    #[test]
    fn whatever_a_program_causes_can_wait_for_the_next_frame() {
        let session = Uuid::nil();
        let start = Instant::now();
        for message in [
            ToUi::Signal {
                session,
                signal: Signal::Bell,
            },
            ToUi::History {
                session,
                before: 0,
                page: Page::default(),
            },
            ToUi::Refused {
                session,
                why: "No.".into(),
            },
        ] {
            let mut pace = Pace::default();
            pace.has_drawn(start);
            pace.note(&Input::Message(message.clone()));
            assert_eq!(pace.rest(start), Some(FRAME), "{message:?}");
        }
    }

    #[test]
    fn a_key_and_its_answer_are_drawn_at_once() {
        let start = Instant::now();
        let mut pace = Pace::default();
        pace.has_drawn(start);
        pace.note(&key());
        assert_eq!(pace.rest(start), None);
        pace.has_drawn(start);

        pace.note(&view());
        assert_eq!(pace.rest(start), None, "the answer");
        pace.has_drawn(start);
        pace.note(&view());
        assert!(pace.rest(start).is_some(), "only the first one");
    }
}
