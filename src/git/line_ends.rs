//! Compares the ends of lines in a file that is in conflict: the space there, how
//! the lines end, and whether the last one has an end at all.
//!
//! Each line of main that is there needs the end that main has, unless only we have
//! changed it. It doesn't matter whether main has just changed it: whoever writes a
//! file anew can lose the ends of all lines, and then each of them is changed.

use std::collections::HashMap;
use std::time::Instant;

use super::hunks::{Lines, lines};
use super::text_lines::{Alignment, Counts, aligned, is_quiet, key};

/// The lines of a text, and whether the last one has an end.
#[derive(Default)]
pub(super) struct Text<'a> {
    pub lines: Lines<'a>,
    is_ended: bool,
}

/// What comes after the last word of a line.
#[derive(Clone, Copy)]
struct End<'a> {
    space: &'a [u8],
    /// It is the end of the text, too.
    is_open: bool,
}

impl End<'_> {
    /// A text that stops within a line doesn't tell how that line would end.
    fn is(self, other: Self) -> bool {
        let is_open = self.is_open || other.is_open;
        let [one, other] = [self, other].map(|end| match end.space.strip_suffix(b"\r") {
            Some(space) if is_open => space,
            _ => end.space,
        });
        one == other
    }
}

impl<'a> Text<'a> {
    pub fn of(text: &'a [u8]) -> Self {
        Self {
            lines: lines(text),
            is_ended: text.ends_with(b"\n"),
        }
    }

    /// Each of them has an end.
    pub fn of_lines(lines: Lines<'a>) -> Self {
        Self {
            lines,
            is_ended: true,
        }
    }

    pub fn to(&self, new: &Self, until: Instant) -> Option<Alignment> {
        let [old, new] = [self, new].map(|text| {
            let keys = text.lines.iter().map(|line| key(line));
            keys.collect::<Vec<_>>()
        });
        aligned(&old, &new, until)
    }

    fn end(&self, at: usize) -> End<'a> {
        let line = self.lines[at];
        End {
            space: &line[key(line).len()..],
            is_open: !self.is_ended && at + 1 == self.lines.len(),
        }
    }

    fn last(&self) -> Option<&'a [u8]> {
        self.lines.last().map(|line| key(line))
    }
}

pub(super) struct Sides<'a, 'b> {
    pub base: &'b Text<'a>,
    pub main: &'b Text<'a>,
    pub ours: &'b Text<'a>,
    pub now: &'b Text<'a>,
    /// Lines of main that others with both changes stand for.
    pub replaced: &'b Counts<'a>,
}

impl Sides<'_, '_> {
    /// Whether an end that main has is gone. `None` if it would take too long.
    pub fn has_lost(&self, until: Instant) -> Option<bool> {
        let Self {
            base,
            main,
            ours,
            now,
            replaced,
        } = self;
        let to_main = base.to(main, until)?;
        let to_ours = base.to(ours, until)?;
        let to_now = main.to(now, until)?;
        let in_now = Counts::of_lines(&now.lines);
        let mut moved = Vec::new();
        for (at, line) in main.lines.iter().enumerate() {
            let line = key(line);
            let end = main.end(at);
            let old = to_main.old[at];
            let is_by_main = old.is_none_or(|old| !base.end(old).is(end));
            let by_us = old.filter(|_| !is_by_main).and_then(|old| to_ours.new[old]);
            let by_us = by_us.map(|at| ours.end(at));
            let fits = |now: End<'_>| now.is(end) || by_us.is_some_and(|ours| ours.is(now));
            if let Some(at) = to_now.new[at] {
                if !fits(now.end(at)) {
                    return Some(true);
                }
            } else if in_now.get(line) > 0 {
                if !is_quiet(line) {
                    moved.push((line, end, by_us));
                }
            } else if is_by_main && (old.is_some() || replaced.get(line) > 0) {
                // We have changed the line too, and it is somewhere in this place.
                let before = to_now.new[..at].iter().rev().find_map(|now| *now);
                let after = to_now.new[at..].iter().find_map(|now| *now);
                let place = before.map_or(0, |at| at + 1)..after.unwrap_or(now.lines.len());
                if !place.is_empty() && !place.into_iter().any(|at| fits(now.end(at))) {
                    return Some(true);
                }
            }
        }
        Some(self.has_lost_moved(&moved) || self.has_lost_last())
    }

    /// Lines that are there in another order than main has them.
    fn has_lost_moved(&self, moved: &[(&[u8], End<'_>, Option<End<'_>>)]) -> bool {
        let mut ends: HashMap<&[u8], Vec<End<'_>>> = HashMap::new();
        for (at, line) in self.now.lines.iter().enumerate() {
            ends.entry(key(line)).or_default().push(self.now.end(at));
        }
        moved.iter().any(|(line, end, ours)| {
            let mut ends = ends.get(line).into_iter().flatten();
            !ends.any(|now| now.is(*end) || ours.is_some_and(|ours| ours.is(*now)))
        })
    }

    fn has_lost_last(&self) -> bool {
        let Self {
            base,
            main,
            ours,
            now,
            ..
        } = self;
        let is_last = |text: &Text<'_>| text.last() == main.last();
        match (main.is_ended, now.is_ended) {
            (true, false) if now.last().is_some() => {
                let is_ours = !ours.is_ended && (base.is_ended || !is_last(now));
                !is_ours
            }
            // Without a line after it, main's new last line can get an end.
            (false, true) => base.is_ended && is_last(base) && is_last(now),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// `|` stands for the end of a line.
    fn has_lost(texts: [&str; 4], replaced: &str, until: Instant) -> Option<bool> {
        let texts = texts.map(|text| text.replace('|', "\n"));
        let [base, main, ours, now] = [0, 1, 2, 3].map(|at| Text::of(texts[at].as_bytes()));
        let sides = Sides {
            base: &base,
            main: &main,
            ours: &ours,
            now: &now,
            replaced: &Counts::of_lines(&lines(replaced.as_bytes())),
        };
        sides.has_lost(until)
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    /// Each has the old lines, those of main, ours, and those of the solution.
    #[test]
    fn an_end_that_main_has_is_missed() {
        for texts in [
            // It is as before, main has added it, or it is at a new line of main.
            ["1\r|2\r|", "1\r|2\r|m\r|", "1\r|2 o\r|", "1|2 o|m\r|"],
            ["1|2|", "1  |2|", "1|2 o|", "1|2 o|"],
            ["1|", "1|m  |", "1 o|", "1 o|m|"],
            // The line itself is at another place.
            ["", "m  |1|2|", "", "1|2|m|"],
            // We have changed the line, and main its end.
            ["1|2|", "1  |2|", "1 o|2|", "1 o|2|"],
            // The last line.
            ["1", "1|", "1", "1"],
            ["", "1|", "o", "o|1"],
            ["1|", "1|m|", "1|o|", "1|o|m"],
            ["1|2|", "1 m|2", "1 o|2|", "1 o|1 m|2|"],
        ] {
            assert_eq!(has_lost(texts, "", soon()), Some(true), "{texts:?}");
        }
        let joined = ["f(a)|", "f(a, m)  |", "f(a, o)|", "f(a, o, m)|"];
        assert_eq!(has_lost(joined, "f(a, m)", soon()), Some(true));
        assert_eq!(has_lost(joined, "", Instant::now()), None);
    }

    #[test]
    fn an_end_that_only_we_have_changed_is_not_missed() {
        for texts in [
            ["1\r|2\r|", "1\r|m\r|2\r|", "1|2|", "1|m\r|2|"],
            ["1|2|3|", "1|2|3|", "1  |2|3|", "2|3|1  |"],
            ["1|", "1|", "1", "1"],
            ["1|", "1|m|", "1|o", "1|m|o"],
            ["1", "1", "1|", "1|"],
            // A new line that is the last one in main isn't in the solution.
            ["", "1|m", "1|o|", "1|m|o|"],
            ["", "1\r|m", "1\r|o\r|", "1\r|m\r|o\r|"],
            // Main has a new last line, or it is gone.
            ["1|", "m", "1 o", "1 o|m|"],
            ["1|2|", "1|2", "1|2|o|", "1|2|o|"],
            // Space alone can be anywhere.
            ["", "1|  |2|", "", "|1|2|"],
            // A line that isn't there is a question of its own.
            ["1|", "1|m  |", "1|o|", "1|o|"],
            ["1|", "1|m|", "1|", ""],
        ] {
            assert_eq!(has_lost(texts, "", soon()), Some(false), "{texts:?}");
        }
    }
}
