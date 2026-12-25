//! Takes out answers of the terminal that come after we have stopped waiting.
//!
//! crossterm makes keys of the colors in them, and `r` alone starts something.
//! It never shows the other answers, unless they are cut after their first byte.

use std::mem::take;

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use jiff::{SignedDuration, Timestamp};

use super::outer::color_names;

/// How long the rest of an answer may take to come. No key of the user is held
/// longer.
const PATIENCE: SignedDuration = SignedDuration::from_secs(2);

/// Looks at all events, as long as answers are missing.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Late {
    /// What has come of an answer, as the terminal sent it.
    start: String,
    /// The events in it. They count after all if it isn't an answer.
    held: Vec<(Event, Timestamp)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fits {
    /// Nothing is missing.
    Whole,
    /// Nobody types that without a pause.
    Start,
    /// The user can have pressed these keys as well, above all `Esc`.
    MaybeStart,
    No,
}

impl Late {
    /// `cut` is what had come of an answer when the wait ended.
    pub fn new(cut: &[u8], now: Timestamp) -> Self {
        let start = str::from_utf8(cut).unwrap_or_default();
        let is_start = matches!(fits(start), Fits::Start | Fits::MaybeStart);
        // This one can also be the key.
        let esc = (start == "\x1b").then(|| (Event::Key(KeyCode::Esc.into()), now));
        Self {
            start: if is_start {
                start.into()
            } else {
                String::new()
            },
            held: esc.into_iter().collect(),
        }
    }

    /// Returns the events that count from now on, in their order.
    pub fn take(&mut self, event: Event, at: Timestamp) -> Vec<(Event, Timestamp)> {
        // This one comes from a signal, also in the middle of an answer.
        if matches!(event, Event::Resize(..)) {
            return vec![(event, at)];
        }
        let text = sent(&event);
        self.start.push_str(&text);
        self.held.push((event, at));
        let fit = if text.is_empty() {
            Fits::No
        } else {
            fits(&self.start)
        };
        match fit {
            Fits::Start | Fits::MaybeStart => return Vec::new(),
            Fits::Whole => {
                self.start.clear();
                self.held.clear();
                return Vec::new();
            }
            Fits::No => {}
        }
        let mut counting = take(&mut self.held);
        self.start.clear();
        // The next answer can start with it.
        if matches!(fits(&text), Fits::Start | Fits::MaybeStart) {
            self.held.extend(counting.pop());
            self.start = text;
        }
        counting
    }

    /// Call this when nothing has come for a moment. Returns the events that
    /// count after all.
    pub fn on_silence(&mut self, now: Timestamp) -> Vec<(Event, Timestamp)> {
        let is_recent = |(_, at): &(_, Timestamp)| now.duration_since(*at) < PATIENCE;
        if fits(&self.start) == Fits::Start && self.held.last().is_some_and(is_recent) {
            return Vec::new();
        }
        // The start stays: its rest can still come.
        let held = take(&mut self.held);
        let text: String = held.iter().map(|(event, _)| sent(event)).collect();
        // Less than that can be a key that only happens to fit.
        if fits(&text) == Fits::Start {
            return Vec::new();
        }
        held
    }

    /// Whether something is held that is probably a key of the user.
    pub fn holds_a_key(&self) -> bool {
        !self.held.is_empty() && fits(&self.start) == Fits::MaybeStart
    }
}

/// What the terminal sent for this event, if it can be a part of an answer.
fn sent(event: &Event) -> String {
    let Event::Key(key) = event else {
        return String::new();
    };
    if key.kind != KeyEventKind::Press || !key.state.is_empty() {
        return String::new();
    }
    match (key.code, key.modifiers - KeyModifiers::SHIFT) {
        (KeyCode::Esc, KeyModifiers::NONE) => "\x1b".into(),
        (KeyCode::Char(c), KeyModifiers::NONE) => c.into(),
        (KeyCode::Char(c), KeyModifiers::ALT) => format!("\x1b{c}"),
        (KeyCode::Char('g'), KeyModifiers::CONTROL) => "\x07".into(),
        _ => String::new(),
    }
}

fn fits(text: &str) -> Fits {
    let Some(rest) = text.strip_prefix('\x1b') else {
        return Fits::No;
    };
    if let Some(color) = rest.strip_prefix(']') {
        let mut all = color_names().map(|name| fits_color(color, &name));
        return all.find(|fits| *fits != Fits::No).unwrap_or(Fits::No);
    }
    let Some(numbers) = rest.strip_prefix("[?") else {
        let is_start = "[?".starts_with(rest);
        return if is_start { Fits::MaybeStart } else { Fits::No };
    };
    let is_whole = numbers.ends_with(['c', 'u']);
    let numbers = numbers.trim_end_matches(['c', 'u']);
    match (numbers, is_whole) {
        ("", false) => Fits::MaybeStart,
        ("", true) => Fits::No,
        _ if !numbers.chars().all(|c| c.is_ascii_digit() || c == ';') => Fits::No,
        (_, false) => Fits::Start,
        (_, true) => Fits::Whole,
    }
}

/// Such as `11;rgb:1e1e/1e1e/2e2e` and its end, for the name `11`.
fn fits_color(text: &str, name: &str) -> Fits {
    let start = format!("{name};rgb");
    if start.starts_with(text) {
        // A digit so soon after `Alt+]` isn't typed, and in a list it would choose.
        let is_sure = !text.is_empty();
        return if is_sure {
            Fits::Start
        } else {
            Fits::MaybeStart
        };
    }
    let Some(rest) = text.strip_prefix(&start) else {
        return Fits::No;
    };
    let rest = rest.strip_prefix('a').unwrap_or(rest);
    let Some(color) = rest.strip_prefix(':') else {
        return if rest.is_empty() {
            Fits::Start
        } else {
            Fits::No
        };
    };
    let end = color.trim_start_matches(|c: char| c.is_ascii_hexdigit() || c == '/');
    match end {
        "" | "\x1b" => Fits::Start,
        "\x07" | "\x1b\\" => Fits::Whole,
        _ => Fits::No,
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyEvent;

    use super::*;

    const COLOR: &str = "\x1b]11;rgb:1e1e/C0c0/2f2f\x1b\\";
    const NOW: Timestamp = Timestamp::UNIX_EPOCH;

    /// What crossterm makes of text that is read at once.
    fn events(text: &str) -> Vec<Event> {
        let mut events = Vec::new();
        let mut rest = text.chars();
        while let Some(c) = rest.next() {
            let key = |c: char, modifiers| match c {
                '\x1b' => KeyCode::Esc.into(),
                '\x07' => KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
                c if c.is_uppercase() => {
                    KeyEvent::new(KeyCode::Char(c), modifiers | KeyModifiers::SHIFT)
                }
                c => KeyEvent::new(KeyCode::Char(c), modifiers),
            };
            let key = match (c, rest.clone().next()) {
                // The second one is lost.
                ('\x1b', Some('\x1b')) => {
                    rest.next();
                    key(c, KeyModifiers::NONE)
                }
                ('\x1b', Some(next)) => {
                    rest.next();
                    key(next, KeyModifiers::ALT)
                }
                _ => key(c, KeyModifiers::NONE),
            };
            events.push(Event::Key(key));
        }
        events
    }

    fn late() -> Late {
        Late::new(b"", NOW)
    }

    /// What counts of these events.
    fn pass(late: &mut Late, events: Vec<Event>) -> Vec<Event> {
        let counting = events.into_iter().flat_map(|event| late.take(event, NOW));
        counting.map(|(event, _)| event).collect()
    }

    fn after(late: &mut Late, millis: i64) -> Vec<Event> {
        let now = NOW + SignedDuration::from_millis(millis);
        let counting = late.on_silence(now).into_iter();
        counting.map(|(event, _)| event).collect()
    }

    #[test]
    fn late_colors_press_no_keys() {
        for name in color_names() {
            for color in ["rgb:0/f/A", "rgba:1e1e/1e1e/2e2e/ffff"] {
                for end in ["\x1b\\", "\x07"] {
                    let answer = format!("\x1b]{name};{color}{end}");
                    let mut late = late();
                    let counting = pass(&mut late, events(&format!("j{answer}{answer}k")));
                    assert_eq!(counting, events("jk"), "{answer:?}");
                    assert_eq!(late, Late::new(b"", NOW), "{answer:?}");
                }
            }
        }
    }

    /// The wait can end in the middle of an answer.
    #[test]
    fn the_rest_of_an_answer_presses_no_keys() {
        for answer in [COLOR, "\x1b[?62;22c", "\x1b[?0u"] {
            for cut in 1..answer.len() {
                let mut late = Late::new(&answer.as_bytes()[..cut], NOW);
                let counting = pass(&mut late, events(&answer[cut..]));
                assert_eq!(counting, [], "{answer:?} after {cut}");
                assert_eq!(late.held, [], "{answer:?} after {cut}");
            }
        }
    }

    #[test]
    fn an_answer_in_two_pieces_presses_no_keys() {
        for cut in 1..COLOR.len() {
            let mut late = late();
            let mut counting = pass(&mut late, events(&COLOR[..cut]));
            counting.extend(pass(&mut late, events(&COLOR[cut..])));
            assert_eq!(counting, [], "after {cut}");
            assert_eq!(late.held, [], "after {cut}");
        }
    }

    /// Only what can't be told from keys of the user counts: `Esc` or `Alt+]`,
    /// never a digit, which would choose in a list, or the `r`.
    #[test]
    fn after_a_pause_the_rest_of_an_answer_still_presses_no_keys() {
        for cut in 1..COLOR.len() {
            let mut late = late();
            let (first, second) = (events(&COLOR[..cut]), events(&COLOR[cut..]));
            let mut counting = pass(&mut late, first.clone());
            counting.extend(after(&mut late, 100));
            counting.extend(pass(&mut late, second));
            let expected = if cut < "\x1b]1".len() { first } else { vec![] };
            assert_eq!(counting, expected, "after {cut}");
        }
    }

    #[test]
    fn keys_that_are_no_answer_all_count() {
        for typed in [
            "jk\r",
            "\x1b\x1b",
            "\x1b]x",
            "\x1b]11;rx",
            "\x1b]11;rgb:12x",
            "\x1b]11;rgb:12\x1bj",
            "\x1b]13;",
            "\x1b]4;16;",
        ] {
            let mut late = late();
            let mut counting = pass(&mut late, events(typed));
            counting.extend(after(&mut late, 2_000));
            assert_eq!(counting, events(typed), "{typed:?}");
        }
        // As a slow connection can cut the last answers.
        for typed in ["[?c", "[?1x", "[A"] {
            let mut late = late();
            let mut keys = events("\x1b");
            keys.extend(events(typed));
            assert_eq!(pass(&mut late, keys.clone()), keys, "{typed:?}");
        }
    }

    #[test]
    fn an_escape_waits_only_for_a_moment() {
        let mut late = late();
        assert_eq!(pass(&mut late, events("\x1b")), []);
        assert_eq!(after(&mut late, 100), events("\x1b"));
        assert_eq!(after(&mut late, 200), []);

        // It was the last thing before the wait ended.
        let mut late = Late::new(b"\x1b", NOW);
        assert_eq!(after(&mut late, 100), events("\x1b"));
    }

    /// crossterm leaves out the start of the answer, so this looks like one that
    /// was cut after its first byte.
    #[test]
    fn an_escape_is_lost_only_if_an_answer_comes_together_with_it() {
        let mut late = late();
        assert_eq!(
            pass(&mut late, events(&format!("\x1b{COLOR}j"))),
            events("j")
        );

        let mut apart = events("\x1b");
        apart.extend(events(&format!("{COLOR}j")));
        let mut both = events("\x1b");
        both.extend(events("j"));
        assert_eq!(pass(&mut late, apart), both);
    }

    #[test]
    fn no_key_is_held_forever() {
        for cut in ["\x1b]11;", "\x1b]11;rgb:1e", "\x1b[?62;"] {
            let mut late = Late::new(cut.as_bytes(), NOW);
            let key = events(if cut.ends_with("11;") { "r" } else { "1" });
            assert_eq!(pass(&mut late, key.clone()), [], "{cut:?}");
            assert_eq!(after(&mut late, 1_900), [], "{cut:?}");
            assert_eq!(after(&mut late, 2_000), key, "{cut:?}");
        }
    }

    /// The digit alone waits for the rest of an answer, but isn't lost.
    #[test]
    fn a_digit_that_is_typed_after_alt_and_a_bracket_counts() {
        let (bracket, digit) = (events("\x1b]"), events("1"));
        let mut late = late();
        assert_eq!(pass(&mut late, bracket.clone()), []);
        assert_eq!(after(&mut late, 10), bracket);
        assert_eq!(pass(&mut late, digit.clone()), []);
        assert_eq!(after(&mut late, 2_000), digit);

        // The next key ends the wait, also if all of them come at once.
        let mut late = Late::new(b"", NOW);
        assert_eq!(pass(&mut late, bracket), []);
        assert_eq!(after(&mut late, 10).len(), 1);
        assert_eq!(pass(&mut late, events("1j")), events("1j"));
        assert_eq!(pass(&mut late, events("\x1b]1j")), events("\x1b]1j"));
    }

    /// Nobody types that much of an answer at once.
    #[test]
    fn an_answer_that_stalls_presses_no_keys() {
        for cut in "\x1b]1".len()..COLOR.len() {
            let mut late = late();
            let mut counting = pass(&mut late, events(&COLOR[..cut]));
            counting.extend(after(&mut late, 60_000));
            counting.extend(pass(&mut late, events(&COLOR[cut..])));
            assert_eq!(counting, [], "after {cut}");
            assert_eq!(late, Late::new(b"", NOW), "after {cut}");
        }
    }

    #[test]
    fn other_events_keep_their_place() {
        let mut late = late();
        let mut all = events("\x1b");
        all.push(Event::Paste("11;r".into()));
        all.push(Event::FocusLost);
        assert_eq!(pass(&mut late, all.clone()), all);

        // The size changes whenever it wants.
        let mut mixed = events(COLOR);
        mixed.insert(4, Event::Resize(80, 24));
        assert_eq!(pass(&mut late, mixed), [Event::Resize(80, 24)]);
    }

    #[test]
    fn a_key_that_is_let_go_is_no_part_of_an_answer() {
        let release = |code| {
            let key = KeyEvent::from(code);
            Event::Key(KeyEvent {
                kind: KeyEventKind::Release,
                ..key
            })
        };
        let mut late = late();
        let mut keys = events("\x1b");
        keys.push(release(KeyCode::Esc));
        assert_eq!(pass(&mut late, keys.clone()), keys);
    }
}
