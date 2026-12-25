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

/// Whether nothing comes of it: some terminals report every move of the mouse,
/// and one without a button only tells that the end of a drag got lost.
fn is_idle(app: &App, input: &Input) -> bool {
    let Input::Terminal(Event::Mouse(event), _) = input else {
        return false;
    };
    match event.kind {
        MouseEventKind::Moved => !app.is_holding(),
        MouseEventKind::Drag(_) | MouseEventKind::Up(_) => !app.wants_drags(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent};
    use jiff::Timestamp;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Cell;
    use uuid::Uuid;

    use super::*;
    use crate::domain::fixtures::{session, snapshot, story};
    use crate::domain::{SessionState, Snapshot};
    use crate::protocol::{Signal, ToUi};
    use crate::terminal::{Changes, Page};
    use crate::ui::inbox::channel;
    use crate::ui::keymap::KeyMap;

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

    const LEFT: MouseButton = MouseButton::Left;

    fn draw(app: &App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
        let frame = terminal
            .draw(|frame| app.draw(frame, Timestamp::UNIX_EPOCH))
            .expect("draw");
        let cells: Vec<&str> = frame.buffer.content.iter().map(Cell::symbol).collect();
        cells.chunks(80).map(<[_]>::concat).collect()
    }

    fn mouse(kind: MouseEventKind, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: 10,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn on_mouse(app: &mut App, kind: MouseEventKind, row: u16) {
        let Event::Mouse(event) = mouse(kind, row) else {
            unreachable!("made here")
        };
        app.on_mouse(event, Timestamp::now());
        draw(app);
    }

    /// The pointer holds the row with this text over the last one.
    fn holding(command: &str, data: Snapshot, text: &str) -> App {
        let mut app = App::new(KeyMap::default());
        app.on_message(ToUi::Snapshot(Box::new(data)));
        for c in command.chars() {
            app.on_key(KeyCode::Char(c).into(), Timestamp::now());
        }
        app.on_key(KeyCode::Enter.into(), Timestamp::now());
        let rows = draw(&app);
        let row = rows.iter().position(|row| row.contains(text));
        let row = row.unwrap_or_else(|| panic!("no {text}: {rows:#?}"));
        on_mouse(
            &mut app,
            MouseEventKind::Down(LEFT),
            u16::try_from(row).expect("small"),
        );
        on_mouse(&mut app, MouseEventKind::Drag(LEFT), 22);
        app
    }

    fn holding_a_story() -> App {
        let stories = (100..140).map(|number| story(&format!("PAY-{number}")));
        let data = Snapshot {
            stories: stories.collect(),
            ..snapshot()
        };
        holding(":backlog", data, "PAY-100")
    }

    /// What the loop gets of this event, if it doesn't throw it away.
    fn passes(app: &App, kind: MouseEventKind) -> bool {
        let (sender, receiver) = channel();
        let event = Input::Terminal(mouse(kind, 12), Timestamp::now());
        sender.send(event).expect("send");
        sender.send(key()).expect("send");
        let first = next(app, &receiver).expect("an input");
        matches!(first, Input::Terminal(Event::Mouse(_), _))
    }

    /// The terminal lost the release. Without this, the thing would stay held.
    #[test]
    fn a_move_without_a_button_ends_every_drag() {
        let data = Snapshot {
            sessions: vec![session("PAY-1", SessionState::Working, 0)],
            ..snapshot()
        };
        for mut app in [holding_a_story(), holding(":agents", data, "PAY-1 ")] {
            let before = draw(&app).concat();
            assert!(before.contains("Esc Cancel"), "{before}");
            assert!(passes(&app, MouseEventKind::Moved));
            on_mouse(&mut app, MouseEventKind::Moved, 12);
            let after = draw(&app).concat();
            assert!(!after.contains("Esc Cancel"), "{after}");
            assert!(!passes(&app, MouseEventKind::Moved), "nothing is held");
        }
    }

    #[test]
    fn a_list_scrolls_on_under_a_resting_pointer() {
        let app = holding_a_story();
        assert!(app.is_scrolling());
        let (_sender, receiver) = channel();
        let start = Instant::now();
        let result = next(&app, &receiver);
        assert!(matches!(result, Err(RecvTimeoutError::Timeout)));
        // Else it would be a row each second.
        assert!(start.elapsed() < REDRAW / 2, "{:?}", start.elapsed());
    }
}
