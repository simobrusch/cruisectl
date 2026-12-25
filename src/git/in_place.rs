//! Finds out whether the lines of main are at their places in a file that was in
//! conflict, wherever else the same line is.
//!
//! How often a line is there tells too little. We can have added the same line
//! further down, such as another check, and then that one would stand for the one of
//! main. But what both sides have kept is in the same order in both, and so is what
//! main has added. So all of that has to be in the solution in this order. A line of
//! main that we have changed can be there in our version instead.

use std::time::Instant;

use super::text_lines::{Alignment, Counts, aligned, is_quiet, key};
use super::versions::all_pairs;

/// The lines of a file on each side, and those of its solution.
pub(super) struct Sides<'a, 'b> {
    pub base: &'b [&'a [u8]],
    pub main: &'b [&'a [u8]],
    pub ours: &'b [&'a [u8]],
    pub now: &'b [&'a [u8]],
    /// Lines of main, each with the one with both changes that stands for it.
    pub joined: Vec<(&'a [u8], &'a [u8])>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Misplaced {
    /// Lines of main that aren't at their place, each with the line of the solution
    /// where it should be, from 1.
    pub gone: Vec<(usize, usize)>,
    /// Lines of the solution that are where main has deleted them.
    pub back: Vec<usize>,
}

/// What one way to compare the texts tells.
struct Way {
    gone: Vec<usize>,
    back: Vec<usize>,
    /// For each line of main, that of the solution.
    now: Vec<Option<usize>>,
}

impl Sides<'_, '_> {
    /// `None` if it would take too long to find out.
    pub fn misplaced(&self, until: Instant) -> Option<Misplaced> {
        // If two lines have changed places, either one can be the moved one. Nobody can
        // tell which, so both have to be fine, from the start and from the end.
        let mut way = self.compared(until)?;
        if way.gone.is_empty() && way.back.is_empty() {
            way = self.compared_from_the_end(until)?;
        }
        let gone = way.gone.into_iter().map(|at| {
            let before = way.now[..at].iter().rev().find_map(|now| *now);
            (at, before.map_or(1, |now| now + 2))
        });
        Some(Misplaced {
            gone: gone.collect(),
            back: way.back,
        })
    }

    fn compared_from_the_end(&self, until: Instant) -> Option<Way> {
        let [base, main, ours, now] = [self.base, self.main, self.ours, self.now].map(|lines| {
            let lines = lines.iter().rev().copied();
            lines.collect::<Vec<_>>()
        });
        let turned = Sides {
            base: &base,
            main: &main,
            ours: &ours,
            now: &now,
            joined: self.joined.iter().rev().copied().collect(),
        };
        let mut way = turned.compared(until)?;
        for (found, all) in [(&mut way.gone, &main), (&mut way.back, &now)] {
            found.reverse();
            for at in found {
                *at = all.len() - 1 - *at;
            }
        }
        way.now.reverse();
        for at in way.now.iter_mut().flatten() {
            *at = now.len() - 1 - *at;
        }
        Some(way)
    }

    fn compared(&self, until: Instant) -> Option<Way> {
        let [base, main, ours, now] = [self.base, self.main, self.ours, self.now].map(|lines| {
            let keys = lines.iter().map(|line| key(line));
            keys.collect::<Vec<_>>()
        });
        let to_main = aligned(&base, &main, until)?;
        let to_ours = aligned(&base, &ours, until)?;
        let from_ours = aligned(&ours, &now, until)?;
        let versions = self.versions(&to_ours, until)?;
        let in_now = Counts::of(now.iter().copied());

        let mut joined = self.joined.clone();
        let mut needed = Vec::new();
        for (at, line) in main.iter().enumerate() {
            let by_us = to_main.old[at].filter(|old| to_ours.new[*old].is_none());
            let version = by_us.map(|old| versions[old]);
            let line = match version {
                // We have deleted it.
                Some(None) => continue,
                // Our version can also be where we have it.
                Some(Some(ours)) if from_ours.new[ours].is_some() => continue,
                Some(Some(version)) if in_now.get(ours[version]) > 0 => ours[version],
                _ => *line,
            };
            let stands = joined.iter().position(|(main, _)| *main == line);
            let line = stands.map_or(line, |at| joined.remove(at).1);
            if !is_quiet(line) {
                needed.push((at, line));
            }
        }
        let lines: Vec<&[u8]> = needed.iter().map(|(_, line)| *line).collect();
        let to_now = aligned(&lines, &now, until)?;
        let mut way = Way {
            gone: Vec::new(),
            back: Vec::new(),
            now: vec![None; main.len()],
        };
        for ((at, _), now) in needed.iter().zip(&to_now.new) {
            way.now[*at] = *now;
            if now.is_none() {
                way.gone.push(*at);
            }
        }

        let is_back = |at: &usize| {
            let old = from_ours.old[*at].and_then(|ours| to_ours.old[ours]);
            let is_deleted = old.is_some_and(|old| to_main.new[old].is_none());
            is_deleted && to_now.old[*at].is_none() && !is_quiet(now[*at])
        };
        way.back = (0..now.len()).filter(is_back).collect();
        Some(way)
    }

    /// For each old line that we have changed, our version of it.
    fn versions(&self, to_ours: &Alignment, until: Instant) -> Option<Vec<Option<usize>>> {
        let mut versions = vec![None; self.base.len()];
        for (old, new) in to_ours.gaps() {
            let (from, to) = (&self.base[old.clone()], &self.ours[new.clone()]);
            for (at, pair) in old.zip(all_pairs(from, to, until)?.new) {
                versions[at] = pair.map(|pair| new.start + pair);
            }
        }
        Some(versions)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::lines;
    use super::*;

    /// The texts are the old lines, main's, ours, and the solution, with words for
    /// lines. Returns what is gone, and what is back.
    fn misplaced(texts: [&str; 4], until: Instant) -> Option<[String; 2]> {
        joined(texts, &[], until)
    }

    /// The same with lines that others stand for.
    fn joined(
        texts: [&str; 4],
        joined: &[(&'static str, &'static str)],
        until: Instant,
    ) -> Option<[String; 2]> {
        let texts = texts.map(|text| text.replace(' ', "\n"));
        let [base, main, ours, now] = [0, 1, 2, 3].map(|at| lines(texts[at].as_bytes()));
        let bytes = |(main, now): &(&'static str, &'static str)| (main.as_bytes(), now.as_bytes());
        let sides = Sides {
            base: &base,
            main: &main,
            ours: &ours,
            now: &now,
            joined: joined.iter().map(bytes).collect(),
        };
        let found = sides.misplaced(until)?;
        let text = |lines: Vec<&[u8]>| String::from_utf8(lines.join(&b' ')).expect("text");
        let gone = found.gone.iter().map(|(at, _)| main[*at]).collect();
        Some([
            text(gone),
            text(found.back.iter().map(|at| now[*at]).collect()),
        ])
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn a_copy_at_another_place_stands_for_no_line_of_main() {
        for (texts, gone, back) in [
            // We have added the same line further down, or further up.
            (["q x a b", "m x a b", "o x a b x", "o m a b x"], "x", ""),
            (["q a b x", "m a b x", "x o a b x", "x o m a b"], "x", ""),
            // The new one is main's.
            (["q x a b", "m x a b x", "o x a b", "o m a b x"], "x", ""),
            (["q x a b", "m x a b x", "o x a b x", "o m x a b"], "x", ""),
            // It is at another place, or gone.
            (["q x a b", "m x a b", "o x a b", "o m a b x"], "x", ""),
            (["q x a b", "m x a b", "o x a b", "o m a b"], "x", ""),
            // Main has deleted one of two, and the other one is gone instead.
            (["q x a x", "m a x", "o x a x", "o m x a"], "x", "x"),
            // We have deleted the one that main has kept.
            (["q x a x b", "m a x b", "o x a b", "o m x a b"], "", "x"),
            // Either one can be the line that we have moved.
            (
                ["q a b y z", "m a b y z", "o b a y z", "o m b y z a"],
                "a",
                "",
            ),
            (
                ["q a b y z", "m a b y z", "o b a y z", "o m a y z b"],
                "b",
                "",
            ),
            // We have changed it, and now neither version is there, or not there.
            (
                ["q c(x) a b", "m c(x) a b", "o c(x,o) a b", "o m a b"],
                "c(x)",
                "",
            ),
            (
                ["q c(x) a b", "m c(x) a b", "o c(x,o) a b", "o m a b c(x,o)"],
                "c(x)",
                "",
            ),
            (
                [
                    "q c(x) a b",
                    "m c(x) a b",
                    "o c(x,o) a b",
                    "o m #c(x,o) a b",
                ],
                "c(x)",
                "",
            ),
            (
                ["q c(x) a b", "m c(x) a b", "o c(x,o) a b", "o m a c(x,o) b"],
                "c(x)",
                "",
            ),
            (
                ["q c(x) a b", "m c(x) a b", "o c(o) a b", "o m a b"],
                "c(x)",
                "",
            ),
            // Two lines are the same, and we have changed one or both.
            (
                ["q c(x) c(x) a", "m c(x) c(x) a", "o c(x,o) a", "o m a"],
                "c(x)",
                "",
            ),
            (
                [
                    "q c(x) c(x) a",
                    "m c(x) c(x) a",
                    "o c(x,1) c(x,2) a",
                    "o m c(x,1) a",
                ],
                "c(x)",
                "",
            ),
            // Main has deleted it, and we have another one.
            (["q x a b", "m a b", "o x a b x", "o m x a b"], "", "x"),
        ] {
            let found = misplaced(texts, soon()).expect("in time");
            assert_eq!(found, [gone, back], "{texts:?}");
        }
        let texts = ["q", "m", "o", "o m"];
        assert_eq!(misplaced(texts, Instant::now()), None);
    }

    #[test]
    fn lines_of_main_that_are_at_their_places_are_not_misplaced() {
        for texts in [
            ["q x a b", "m x a b", "o x a b x", "o m x a b x"],
            // Only our copy is gone.
            ["q x a b", "m x a b", "o x a b x", "o m x a b"],
            ["q a b c", "x a b c", "o a b x c", "o x a b c"],
            // We have moved or deleted it.
            ["q x a b", "m x a b", "o a b x", "o m a b x"],
            ["q x a b", "m x a b", "o a b", "o m a b"],
            ["q a b z", "m a b z", "o b a z", "o m b a z"],
            // We have changed it, or replaced it by something else.
            ["q c(x) a b", "m c(x) a b", "o c(x,o) a b", "o m c(x,o) a b"],
            ["q c(x) a b", "m c(x) a b", "o c(x,o) a b", "o m c(x) a b"],
            ["q c(x) a b", "m c(x) a b", "o d a b", "o m a b"],
            [
                "q c(x) c(x) a",
                "m c(x) c(x) a",
                "o c(x,1) c(x,2) a",
                "o m c(x,1) c(x,2) a",
            ],
            // Our version is where we have it, and the solution has more of main before it
            // or after it.
            ["q n c(x) z", "q n s c(x) z", "o c(x,o) z", "o c(x,o) n s z"],
            // Or it is where main has it.
            ["q c(x) z", "q m c(x) z", "c(x,o) o p z", "o p m c(x,o) z"],
            // Main has moved it.
            ["q x a b", "m a b x", "o x a b", "o m a b x"],
            ["q x a", "m a x", "o x a", "o m a x"],
            ["x b", "b x", "x", "b x x"],
            // Our copy is before it.
            ["x", "x", "o x", "x o x"],
            // Main has deleted one of two.
            ["q x a x", "m a x", "o x a x", "o m a x"],
            // Brackets say nothing.
            ["q } a b", "m } a b", "o } a b }", "o m a b }"],
            ["q } a b", "m a b", "o } a b", "o m } a b"],
        ] {
            let found = misplaced(texts, soon()).expect("in time");
            assert_eq!(found, ["", ""], "{texts:?}");
        }
    }

    #[test]
    fn a_line_that_is_gone_comes_with_its_place() {
        let [base, main, ours, now] = [
            b"a\nq\nb\nx\nc",
            b"a\nm\nb\nx\nc",
            b"a\no\nb\nx\nc",
            b"a\no\nm\nb\nc",
        ];
        let [base, main, ours, now] = [&base[..], main, ours, now].map(lines);
        let sides = Sides {
            base: &base,
            main: &main,
            ours: &ours,
            now: &now,
            joined: Vec::new(),
        };
        let found = sides.misplaced(soon()).expect("in time");
        assert_eq!(found.gone, [(3, 5)]);
    }

    #[test]
    fn a_line_with_both_changes_is_where_that_of_main_would_be() {
        let lines = [("f(a,m)", "f(a,o,m)")];
        for (now, gone) in [
            ("o f(a,o,m) x y", ""),
            ("o x y f(a,o,m)", "f(a,m)"),
            ("f(a,o,m) o x y", ""),
        ] {
            let texts = ["q f(a) x y", "q f(a,m) x y", "o f(a,o) x y", now];
            let found = joined(texts, &lines, soon()).expect("in time");
            assert_eq!(found, [gone, ""], "{now}");
        }
    }
}
