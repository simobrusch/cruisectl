//! Finds out whether the lines of main are at their places in a file that was in
//! conflict, wherever else the same line is.
//!
//! How often a line is there tells too little. We can have added the same line
//! further down, such as another check, and then that one would stand for the one of
//! main. But what both sides have kept is in the same order in both, and so is what
//! main has added. So all of that has to be in the solution in this order. A line of
//! main that we have changed can be there in our version instead.
//!
//! That isn't enough next to a new block of ours that has the same line, such as
//! `@login` before two functions. Without the one of main, its lines are still in this
//! order. So no line of main may be gone from where we have it while another line of
//! ours stands for it. Often the text doesn't tell which one of ours is main's. Then it
//! counts as gone if any that can be main's is gone.

use std::ops::Range;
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
        // Lines of the solution that are none of ours.
        let others = now.iter().zip(&from_ours.old);
        let others = others.filter_map(|(line, ours)| ours.is_none().then_some(*line));
        let others = Counts::of(others);

        let ranges = ranges(&base, &ours, &to_main, &to_ours);
        let mut lost = lost(&ranges, &ours, &from_ours, until)?;

        let mut joined = self.joined.clone();
        let mut needed = Vec::new();
        for (at, line) in main.iter().enumerate() {
            let old = to_main.old[at];
            let is_kept = old.is_some_and(|old| to_ours.new[old].is_some());
            // Where we have this line, or our version of it.
            let our = old.and_then(|old| to_ours.new[old].or(versions[old]));
            let line = match our {
                // We have deleted it.
                None if old.is_some() => continue,
                // Our version can also be where we have it.
                Some(our) if !is_kept && from_ours.new[our].is_some() => continue,
                Some(our) if !is_kept && others.get(ours[our]) > 0 => ours[our],
                _ => *line,
            };
            let stands = joined.iter().position(|(main, _)| *main == line);
            let line = stands.map_or(line, |at| joined.remove(at).1);
            if !is_quiet(line) {
                needed.push((at, line, old.map_or(0..0, |old| ranges[old].clone())));
            }
        }
        let lines: Vec<&[u8]> = needed.iter().map(|(_, line, _)| *line).collect();
        let to_now = aligned(&lines, &now, until)?;
        let mut way = Way {
            gone: Vec::new(),
            back: Vec::new(),
            now: vec![None; main.len()],
        };
        for ((at, _, places), now) in needed.iter().zip(&to_now.new) {
            if Instant::now() >= until {
                return None;
            }
            way.now[*at] = *now;
            // If it can be gone from where we have it, another line of ours doesn't stand
            // for it.
            let is_other = now.is_some_and(|now| from_ours.old[now].is_some());
            let mut runs = touched(&mut lost, places, &ours);
            let run = runs.find(|run| is_other && run.gone > 0);
            if let Some(run) = run {
                run.gone -= 1;
                way.gone.push(*at);
            } else if now.is_none() {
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

/// For each old line that both sides have kept, where it can be in ours: at each line in
/// the range that says the same. If we have added the same line close to it, nobody can
/// tell which one is the old one.
fn ranges(
    base: &[&[u8]],
    ours: &[&[u8]],
    to_main: &Alignment,
    to_ours: &Alignment,
) -> Vec<Range<usize>> {
    let mut ranges = vec![0..0; to_ours.new.len()];
    let kept = to_ours.new.iter().enumerate();
    let kept: Vec<(usize, &[u8])> = kept
        .filter_map(|(old, new)| Some((old, ours[(*new)?])))
        .collect();
    let mut at = 0;
    for (old, line) in &kept {
        while ours[at] != *line {
            at += 1;
        }
        ranges[*old].start = at;
        at += 1;
    }
    let mut end = ours.len();
    for (old, line) in kept.iter().rev() {
        while ours[end - 1] != *line {
            end -= 1;
        }
        ranges[*old].end = end;
        end -= 1;
    }
    // Main may have deleted some of a few equal lines directly below each other. Then
    // nobody can tell which ones, and each one that is left can be where any was.
    let mut start = 0;
    for same in base.chunk_by(|one, other| one == other) {
        let run = start..start + same.len();
        start = run.end;
        let by_us: Vec<usize> = run.filter(|old| to_ours.new[*old].is_some()).collect();
        let by_both = by_us.iter().copied();
        let by_both: Vec<usize> = by_both.filter(|old| to_main.new[*old].is_some()).collect();
        let last = by_us.len() - by_both.len();
        let places: Vec<_> = (0..by_both.len())
            .map(|at| ranges[by_us[at]].start..ranges[by_us[last + at]].end)
            .collect();
        for old in by_us {
            ranges[old] = 0..0;
        }
        for (old, places) in by_both.into_iter().zip(places) {
            ranges[old] = places;
        }
    }
    ranges
}

/// Equal lines of ours directly below each other. Only their number counts, since the
/// text is the same whichever one is gone.
struct Run {
    places: Range<usize>,
    /// So many that can be old ones are gone.
    gone: usize,
}

/// Those that say the same as the first line of `range`, and that are in it.
fn touched<'r>(
    runs: &'r mut [Run],
    range: &'r Range<usize>,
    ours: &'r [&[u8]],
) -> impl Iterator<Item = &'r mut Run> {
    let first = runs.partition_point(|run| run.places.end <= range.start);
    let runs = runs[first..].iter_mut();
    let runs = runs.take_while(|run| run.places.start < range.end);
    runs.filter(|run| ours[run.places.start] == ours[range.start])
}

/// Which lines of ours are gone that can be old ones. Those that only we have go first.
fn lost(
    ranges: &[Range<usize>],
    ours: &[&[u8]],
    from_ours: &Alignment,
    until: Instant,
) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    let mut start = 0;
    for same in ours.chunk_by(|one, other| one == other) {
        let places = start..start + same.len();
        start = places.end;
        runs.push(Run { places, gone: 0 });
    }
    // First how many old lines can be in each run.
    for range in ranges.iter().filter(|range| !range.is_empty()) {
        if Instant::now() >= until {
            return None;
        }
        for run in touched(&mut runs, range, ours) {
            run.gone += 1;
        }
    }
    for run in &mut runs {
        let left = from_ours.new[run.places.clone()].iter().flatten().count();
        run.gone = run.gone.min(run.places.len()).saturating_sub(left);
    }
    Some(runs)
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
    fn an_equal_line_of_ours_right_next_to_it_stands_for_no_line_of_main() {
        // All lines of main are still there in main's order.
        for (texts, gone) in [
            (["q l f z", "m l f z", "o l g l f z", "o m l g f z"], "l"),
            (
                ["q i c u z", "m i c u z", "o i c j c u z", "o m i j c u z"],
                "c",
            ),
            (["q l f z", "m l f z", "o l g l f z", "o m l g f z l"], "l"),
            // Nobody can tell which one of ours is main's.
            (["q l f z", "m l f z", "o l g l f z", "o m g l f z"], "l"),
            // Our version of it.
            (
                [
                    "q i c(x) u",
                    "m i c(x) u",
                    "o i c(x,o) j c(x,o) u",
                    "o m i j c(x,o) u",
                ],
                "c(x)",
            ),
            // One of main's two is gone.
            (
                ["q l l f z", "m l l f z", "o l g l l f z", "o m l g l f z"],
                "l",
            ),
            (
                [
                    "q l l f z",
                    "m l l f z",
                    "o l l g h l f z",
                    "o m l g h l f z",
                ],
                "l",
            ),
            // It can be the first or the last one of ours.
            (
                ["q f l g f", "m f g f", "o f l f g l g", "o m f f l g"],
                "g",
            ),
            (["q l f f l", "m f l", "o l f l z l", "o m l l"], "l"),
            // Main has deleted one of a few, and nobody can tell which one.
            (["q g g", "m g", "o g l g", "o m g"], "g"),
            (
                [
                    "q a r t a w r l k a t s k k g g g s",
                    "m a r t k a w k r l k l a t s k k g g s",
                    "o a r g l a t a w r t a l k a t s k g l g g g w s",
                    "o m a r g l a t k a w k r t a l k l a t s k l g g w s",
                ],
                "g",
            ),
        ] {
            let found = misplaced(texts, soon()).expect("in time");
            assert_eq!(found, [gone, ""], "{texts:?}");
        }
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
            [
                "q i c(x) u",
                "m i c(x) u",
                "o i c(x,o) j c(x,o) u",
                "o m i c(x) j c(x,o) u",
            ],
            // Ours is right next to it.
            ["q l f z", "m l f z", "o l g l f z", "o m l g l f z"],
            // They are directly below each other, so the text is the same.
            ["q l f z", "m l f z", "o l l f z", "o m l f z"],
            ["q l l f z", "m l f z", "o l l f z", "o m l f z"],
            // Only a line of ours between them is gone, or nothing.
            ["q l f z", "m l f z", "o l g l f z", "o m l l f z"],
            ["q l l f", "m l l f", "o l g l g l f", "o m l g l g l f"],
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
