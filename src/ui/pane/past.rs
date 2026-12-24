//! The text of a program as it was at one moment, with the lines above it. It
//! stands still while the user reads, and the program runs on.
//!
//! Lines above come in pages from the engine. The program may have written more
//! by then, but every line has a number, so each page finds its place.

use std::rc::Rc;

use jiff::{SignedDuration, Timestamp};

use crate::protocol::HISTORY_PAGE;
use crate::terminal::{Addresses, Page, Row, View};

/// Without an answer for so long, the question is asked again.
const PATIENCE: SignedDuration = SignedDuration::from_secs(2);

#[derive(Debug, Clone)]
pub struct Line {
    pub row: Row,
    links: Rc<Addresses>,
}

impl Line {
    pub fn address(&self, number: u32) -> Option<&str> {
        self.links.get(number)
    }
}

#[derive(Debug)]
pub struct Past {
    /// The number of the first line, as the engine counts them.
    first: u64,
    /// The oldest one first, without a gap.
    lines: Vec<Line>,
    /// When the lines above the first one were asked for.
    asked: Option<Timestamp>,
    has_more: bool,
}

impl Past {
    pub fn of(view: &View) -> Self {
        Self {
            first: view.first,
            lines: lines(view.rows.clone(), view.links.clone()).collect(),
            asked: None,
            has_more: !view.modes.alternate_screen,
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The number of the first line.
    pub fn first(&self) -> u64 {
        self.first
    }

    pub fn has_more(&self) -> bool {
        self.has_more
    }

    /// Which lines to ask for, unless the answer is on its way: so many above the
    /// one with this number.
    pub fn ask(&mut self, now: Timestamp) -> Option<(u64, usize)> {
        let is_waiting = self
            .asked
            .is_some_and(|asked| now.duration_since(asked) < PATIENCE);
        if !self.has_more || is_waiting {
            return None;
        }
        self.asked = Some(now);
        Some((self.first, HISTORY_PAGE))
    }

    /// Nobody will answer the question any more.
    pub fn forget_question(&mut self) {
        self.asked = None;
    }

    /// Takes the lines above the one with the number `before`. Returns how many
    /// are new, or `None` if they are not for the last question.
    pub fn take(&mut self, before: u64, page: Page) -> Option<usize> {
        if self.asked.is_none() || before != self.first {
            return None;
        }
        self.asked = None;
        let count = page.rows.len();
        let end = u64::try_from(count).ok().map(|count| page.first + count);
        // Lines that are gone leave a gap, which must not look like none.
        if count == 0 || end != Some(self.first) {
            self.has_more = false;
            return Some(0);
        }
        self.has_more = page.more;
        self.first = page.first;
        self.lines.splice(0..0, lines(page.rows, page.links));
        Some(count)
    }
}

fn lines(rows: Vec<Row>, links: Addresses) -> impl Iterator<Item = Line> {
    let links = Rc::new(links);
    rows.into_iter().map(move |row| Line {
        row,
        links: Rc::clone(&links),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{Screen, Size};

    const SIZE: Size = Size {
        columns: 40,
        rows: 6,
    };
    const NOW: Timestamp = Timestamp::UNIX_EPOCH;

    fn screen(lines: std::ops::RangeInclusive<usize>, scrollback: usize) -> Screen {
        let mut screen = Screen::new(SIZE, scrollback);
        write(&mut screen, lines);
        screen
    }

    fn write(screen: &mut Screen, lines: std::ops::RangeInclusive<usize>) {
        for line in lines {
            screen.feed(format!("line {line}\r\n").as_bytes());
        }
    }

    /// Asks as often as needed. Before each answer, the program does something.
    fn load(past: &mut Past, screen: &mut Screen, mut meanwhile: impl FnMut(&mut Screen)) {
        while let Some((before, count)) = past.ask(NOW) {
            meanwhile(screen);
            past.take(before, screen.history(before, count));
        }
    }

    fn texts(past: &Past) -> Vec<String> {
        let texts = past.lines().iter().map(|line| line.row.text());
        texts.filter(|text| !text.is_empty()).collect()
    }

    fn expected(lines: std::ops::RangeInclusive<usize>) -> Vec<String> {
        lines.map(|line| format!("line {line}")).collect()
    }

    #[test]
    fn all_lines_come_once_and_in_order() {
        let mut screen = screen(1..=700, 5_000);
        let mut past = Past::of(&screen.view());

        load(&mut past, &mut screen, |_| {});

        assert_eq!(texts(&past), expected(1..=700));
        assert!(!past.has_more());
    }

    /// The view that the user has is always a little older than the page.
    #[test]
    fn a_program_that_writes_on_changes_nothing_of_it() {
        let mut screen = screen(1..=700, 5_000);
        let mut past = Past::of(&screen.view());
        let mut last = 700;

        load(&mut past, &mut screen, |screen| {
            write(screen, last + 1..=last + 5);
            last += 5;
        });

        assert_eq!(texts(&past), expected(1..=700));
    }

    /// A progress bar, or a prompt that is drawn anew.
    #[test]
    fn a_line_that_changes_above_the_cursor_is_no_obstacle() {
        let mut screen = screen(1..=100, 5_000);
        let mut past = Past::of(&screen.view());

        load(&mut past, &mut screen, |screen| {
            screen.feed(b"\x1b[3A\rchanged\x1b[3B\r");
        });

        assert_eq!(texts(&past), expected(1..=100));
    }

    /// The same text all over says nothing about the place.
    #[test]
    fn lines_that_look_the_same_are_all_there() {
        let mut screen = Screen::new(SIZE, 5_000);
        screen.feed("same\r\n".repeat(500).as_bytes());
        let mut past = Past::of(&screen.view());

        load(&mut past, &mut screen, |screen| {
            screen.feed(b"same\r\nsame\r\n");
        });

        assert_eq!(texts(&past).len(), 500);
    }

    /// Then the number of lines stays the same while they move up.
    #[test]
    fn a_full_history_that_moves_leaves_no_gap_and_nothing_twice() {
        let mut screen = screen(1..=900, 500);
        let mut past = Past::of(&screen.view());
        let mut last = 900;

        load(&mut past, &mut screen, |screen| {
            write(screen, last + 1..=last + 40);
            last += 40;
        });

        let texts = texts(&past);
        assert!(texts.len() > 400, "{}", texts.len());
        assert_eq!(texts, expected(901 - texts.len()..=900));
        assert!(!past.has_more());
    }

    #[test]
    fn a_flood_ends_the_search_for_older_lines() {
        let mut screen = screen(1..=50, 100);
        let mut past = Past::of(&screen.view());

        load(&mut past, &mut screen, |screen| {
            write(screen, 51..=1_050);
        });

        assert_eq!(texts(&past), expected(46..=50));
        assert!(!past.has_more());
    }

    #[test]
    fn only_the_answer_to_the_last_question_counts() {
        let mut screen = screen(1..=700, 5_000);
        let old = screen.view();
        let mut past = Past::of(&old);
        assert_eq!(past.ask(NOW), Some((old.first, HISTORY_PAGE)));
        assert_eq!(past.ask(NOW), None, "one at a time");
        let page = screen.history(old.first, 200);
        assert_eq!(past.take(300, page.clone()), None);

        // Wrapped anew, no line is what it was.
        screen.resize(Size {
            columns: 60,
            ..SIZE
        });
        let mut past = Past::of(&screen.view());
        past.ask(NOW);
        assert_eq!(past.take(old.first, page), None);
        assert_eq!(past.lines().len(), 6);
    }

    #[test]
    fn a_question_without_an_answer_is_asked_again() {
        let mut past = Past::of(&screen(1..=700, 5_000).view());
        let question = past.ask(NOW);
        assert!(question.is_some());

        let later = |seconds| NOW + SignedDuration::from_secs(seconds);
        assert_eq!(past.ask(later(1)), None);
        assert_eq!(past.ask(later(2)), question);
    }

    #[test]
    fn the_alternate_screen_has_nothing_above() {
        let mut screen = screen(1..=50, 100);
        screen.feed(b"\x1b[?1049h");
        assert_eq!(Past::of(&screen.view()).ask(NOW), None);
    }
}
