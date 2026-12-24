//! Which keys go to the program, and which ones lead out of it.
//!
//! The way out is looked at before anything is sent, so no program can take it
//! away: Neovim's `Ctrl+\` `Ctrl+n`, and the short one that the user can set.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use jiff::{SignedDuration, Timestamp};

use super::way_out::{WayOut, is_ctrl};

/// A second way out that comes sooner is from a key that is held down.
const REPEATS: SignedDuration = SignedDuration::from_millis(100);
/// And one that comes later has nothing to do with the first.
const TOGETHER: SignedDuration = SignedDuration::from_secs(1);

/// What becomes of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// These go to the program, in this order. There may be none.
    Send(Vec<KeyEvent>),
    /// It is for us, and from now on all others are too.
    Leave,
}

#[derive(Debug, Default)]
pub struct Typing {
    is_on: bool,
    way_out: WayOut,
    /// `Ctrl+\` as long as the next key can make it the way out, with all that
    /// the terminal told about it.
    held: Vec<KeyEvent>,
    /// Keys that the program saw going down. It also gets their end, wherever the
    /// user is by then.
    down: Vec<KeyCode>,
    /// The last short way out, unless something else came after it.
    last_way_out: Option<Timestamp>,
}

impl Typing {
    pub fn is_on(&self) -> bool {
        self.is_on
    }

    pub fn set_way_out(&mut self, way_out: WayOut) {
        self.way_out = way_out;
    }

    /// The user did something else, so the next way out is the first again.
    pub fn forget_way_out(&mut self) {
        self.last_way_out = None;
    }

    pub fn begin(&mut self) {
        self.is_on = true;
        self.last_way_out = None;
    }

    /// Forgets a held key: who leaves by another way has given it up.
    pub fn leave(&mut self) {
        self.is_on = false;
        self.held.clear();
        self.last_way_out = None;
    }

    /// The key that waits for the next one.
    pub fn is_holding(&self) -> bool {
        !self.held.is_empty()
    }

    /// The held key, before something else than a key follows.
    pub fn flush(&mut self) -> Vec<KeyEvent> {
        let held = std::mem::take(&mut self.held);
        self.note_down(&held);
        held
    }

    /// Any key while typing. `is_exact` is whether the terminal can tell `Ctrl+4`
    /// from `Ctrl+\`.
    pub fn on_key(&mut self, event: KeyEvent, is_exact: bool, now: Timestamp) -> Fate {
        if event.kind == KeyEventKind::Release {
            return Fate::Send(self.on_release(event));
        }
        if self.way_out.is(event) {
            self.leave();
            self.last_way_out = Some(now);
            return Fate::Leave;
        }
        if self.is_holding() && is_ctrl(event, 'n') {
            self.leave();
            return Fate::Leave;
        }
        let is_first = is_ctrl(event, '\\') || (!is_exact && is_ctrl(event, '4'));
        if is_first && event.kind == KeyEventKind::Repeat && self.is_holding() {
            self.held.push(event);
            return Fate::Send(Vec::new());
        }
        let mut sent = self.flush();
        if is_first {
            self.held.push(event);
        } else {
            self.note_down(&[event]);
            sent.push(event);
        }
        Fate::Send(sent)
    }

    /// The end of a key press, in any mode.
    pub fn on_release(&mut self, event: KeyEvent) -> Vec<KeyEvent> {
        if let Some(first) = self.held.first()
            && first.code == event.code
        {
            self.held.push(event);
            return Vec::new();
        }
        let is_known = self.down.iter().position(|code| is_same(*code, event.code));
        let known = is_known.map(|index| self.down.swap_remove(index));
        known.map(|_| event).into_iter().collect()
    }

    /// The short way out once more, right after it led out, is meant for the
    /// program. The user then types again.
    pub fn takes_back(&mut self, event: KeyEvent, now: Timestamp) -> Option<KeyEvent> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        let is_it = self.way_out.is(event) && self.was_just_out(now);
        let is_again = is_it && !self.repeats(event, now);
        self.last_way_out = is_it.then_some(now);
        if !is_again {
            return None;
        }
        self.is_on = true;
        self.note_down(&[event]);
        Some(event)
    }

    fn was_just_out(&self, now: Timestamp) -> bool {
        let since = self.last_way_out.map(|last| now.duration_since(last));
        since.is_some_and(|since| since < TOGETHER)
    }

    /// Whether it is the same press as the last one.
    fn repeats(&self, event: KeyEvent, now: Timestamp) -> bool {
        let since = self.last_way_out.map(|last| now.duration_since(last));
        let is_soon = since.is_some_and(|since| (SignedDuration::ZERO..REPEATS).contains(&since));
        is_soon || event.kind == KeyEventKind::Repeat
    }

    fn note_down(&mut self, sent: &[KeyEvent]) {
        for event in sent {
            self.down.retain(|code| !is_same(*code, event.code));
            if event.kind != KeyEventKind::Release {
                self.down.push(event.code);
            }
        }
    }
}

/// Shift can change between the start and the end of a press.
fn is_same(one: KeyCode, other: KeyCode) -> bool {
    match (one, other) {
        (KeyCode::Char(one), KeyCode::Char(other)) => one.to_lowercase().eq(other.to_lowercase()),
        _ => one == other,
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    fn ctrl(key: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL)
    }

    fn plain(key: char) -> KeyEvent {
        KeyEvent::from(KeyCode::Char(key))
    }

    fn of_kind(event: KeyEvent, kind: KeyEventKind) -> KeyEvent {
        KeyEvent { kind, ..event }
    }

    fn at(milliseconds: i64) -> Timestamp {
        Timestamp::from_millisecond(milliseconds).expect("a time")
    }

    fn typing() -> Typing {
        let mut typing = Typing::default();
        typing.begin();
        typing
    }

    #[test]
    fn both_ways_lead_out_and_send_nothing() {
        for key in ['\\', '4'] {
            let mut typing = typing();
            assert_eq!(typing.on_key(ctrl(key), false, at(0)), Fate::Send(vec![]));
            assert!(typing.is_holding());
            assert_eq!(typing.on_key(ctrl('n'), false, at(9)), Fate::Leave);
            assert!(!typing.is_on() && !typing.is_holding());
        }
        let mut typing = typing();
        assert_eq!(typing.on_key(ctrl('q'), false, at(0)), Fate::Leave);
        assert!(!typing.is_on());
    }

    /// Also in the middle of the longer way.
    #[test]
    fn the_short_way_out_works_after_the_start_of_the_long_one() {
        let mut typing = typing();
        typing.on_key(ctrl('\\'), false, at(0));
        assert_eq!(typing.on_key(ctrl('q'), false, at(1)), Fate::Leave);
    }

    #[test]
    fn a_held_key_goes_on_with_the_next_one() {
        let mut typing = typing();
        typing.on_key(ctrl('\\'), true, at(0));
        let sent = typing.on_key(plain('n'), true, at(1));
        assert_eq!(sent, Fate::Send(vec![ctrl('\\'), plain('n')]));

        // Twice sends the first and holds the second.
        typing.on_key(ctrl('\\'), true, at(2));
        let sent = typing.on_key(ctrl('\\'), true, at(3));
        assert_eq!(sent, Fate::Send(vec![ctrl('\\')]));
        assert_eq!(typing.flush(), [ctrl('\\')]);
        assert!(!typing.is_holding());
    }

    #[test]
    fn a_terminal_that_tells_them_apart_can_send_ctrl_4() {
        let sent = typing().on_key(ctrl('4'), true, at(0));
        assert_eq!(sent, Fate::Send(vec![ctrl('4')]));
    }

    #[test]
    fn a_program_gets_the_end_of_each_key_that_it_saw() {
        let mut typing = typing();
        let up = |event| of_kind(event, KeyEventKind::Release);
        typing.on_key(plain('A'), true, at(0));
        // Shift was let go first.
        assert_eq!(typing.on_release(up(plain('a'))), [up(plain('a'))]);
        assert!(typing.on_release(up(plain('a'))).is_empty());

        // The end of a key after the way out.
        typing.on_key(plain('b'), true, at(1));
        typing.on_key(ctrl('q'), true, at(2));
        assert_eq!(typing.on_release(up(plain('b'))), [up(plain('b'))]);
        assert!(typing.on_release(up(ctrl('q'))).is_empty());
        assert!(typing.on_release(up(plain('x'))).is_empty());
    }

    #[test]
    fn a_held_key_goes_with_its_end() {
        let mut typing = typing();
        let up = of_kind(ctrl('\\'), KeyEventKind::Release);
        typing.on_key(ctrl('\\'), true, at(0));
        assert!(typing.on_release(up).is_empty());

        let sent = typing.on_key(plain('x'), true, at(1));
        assert_eq!(sent, Fate::Send(vec![ctrl('\\'), up, plain('x')]));
    }

    #[test]
    fn ctrl_q_twice_is_for_the_program() {
        let mut typing = typing();
        typing.on_key(ctrl('q'), false, at(0));
        assert_eq!(typing.takes_back(ctrl('q'), at(300)), Some(ctrl('q')));
        assert!(typing.is_on());

        // Not after another key.
        typing.on_key(ctrl('q'), false, at(1_000));
        assert_eq!(typing.takes_back(plain('j'), at(1_300)), None);
        assert_eq!(typing.takes_back(ctrl('q'), at(1_600)), None);
        assert!(!typing.is_on());
    }

    /// The way out must work for a finger that stays on the key as well.
    #[test]
    fn a_held_ctrl_q_ends_outside() {
        for kind in [KeyEventKind::Press, KeyEventKind::Repeat] {
            let mut typing = typing();
            typing.on_key(ctrl('q'), false, at(0));
            for time in (500..2_000).step_by(33) {
                let event = of_kind(ctrl('q'), kind);
                if typing.is_on() {
                    typing.on_key(event, false, at(time));
                } else {
                    typing.takes_back(event, at(time));
                }
            }
            assert!(!typing.is_on(), "{kind:?}");
        }
    }
}
