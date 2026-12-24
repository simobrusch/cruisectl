//! Finds out whether one place of a file has what main has changed there.
//!
//! Main's new lines have to be there as main wrote them, in main's order, and as
//! often as main and we together need them. Those that main has deleted may not.
//! The only other way is a line that both sides have changed, see `joined`.
//! Whatever nobody can tell counts as missing.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Instant;

use super::hunks::{Lines, Part};
use super::joined::Both;
use super::text_lines::{Alignment, Counts, Gap, aligned, is_quiet, key, more_in};
use super::versions::Sides;

/// In a bigger change, nobody can tell which line stands for which one.
const FEW: usize = 16;

/// Lines of main that a place lacks, and lines that main has deleted but that
/// are still there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Lacks<'a> {
    pub added: Lines<'a>,
    pub removed: Lines<'a>,
    /// Lines that no side has, but that stand for one of main and one of ours.
    pub joined: Lines<'a>,
    /// The lines of main that these stand for.
    pub replaced: Lines<'a>,
}

impl Lacks<'_> {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// Brackets only tell something if there is nothing else.
    pub fn without_quiet(mut self) -> Self {
        let mut all = self.added.iter().chain(&self.removed);
        if !all.all(|line| is_quiet(line)) {
            self.added.retain(|line| !is_quiet(line));
            self.removed.retain(|line| !is_quiet(line));
        }
        self
    }
}

/// The versions of one place. `now` is the solution.
#[derive(Clone, Debug, Default)]
pub(super) struct Place<'a> {
    pub base: Lines<'a>,
    pub main: Lines<'a>,
    pub ours: Lines<'a>,
    pub now: Lines<'a>,
}

/// The place of each conflict: all that is between the lines before and after it
/// that are still there. Conflicts with nothing left between them share one, so
/// that no line stands for both. Each comes with its first line, from 1.
pub(super) fn places<'a>(
    parts: &[Part<'a>],
    now: &[&'a [u8]],
    until: Instant,
) -> Option<Vec<(usize, Place<'a>)>> {
    // Stands for a conflict, and no line is like it.
    const CONFLICT: &[u8] = b"\n";
    let mut known: Vec<(&[u8], &Part<'a>)> = Vec::new();
    for part in parts {
        match part {
            Part::Clean(lines) => known.extend(lines.iter().map(|line| (key(line), part))),
            Part::Conflict(_) => known.push((CONFLICT, part)),
        }
    }
    let keys: Vec<&[u8]> = known.iter().map(|(line, _)| *line).collect();
    let gaps = aligned(&keys, &keys_of(now), until)?.gaps();
    let has_conflict = |(old, _): &Gap| keys[old.clone()].contains(&CONFLICT);
    let places = gaps.into_iter().filter(has_conflict).map(|(old, new)| {
        let mut place = Place {
            now: now[new.clone()].to_vec(),
            ..Place::default()
        };
        for (line, part) in &known[old] {
            match part {
                Part::Clean(_) => {
                    for side in [&mut place.base, &mut place.main, &mut place.ours] {
                        side.push(line);
                    }
                }
                Part::Conflict(hunk) => {
                    place.base.extend(&hunk.base);
                    place.main.extend(&hunk.main);
                    place.ours.extend(&hunk.ours);
                }
            }
        }
        (new.start + 1, place)
    });
    Some(places.collect())
}

fn keys_of<'a>(lines: &[&'a [u8]]) -> Vec<&'a [u8]> {
    lines.iter().map(|line| key(line)).collect()
}

impl<'a> Place<'a> {
    /// `None` if it would take too long to find out.
    pub fn lacks(&self, until: Instant) -> Option<Lacks<'a>> {
        let look = Look::new(self, until)?;
        let is_loud = |lines: &Lines<'_>, places: &[Range<usize>]| {
            let mut lines = places.iter().flat_map(|place| &lines[place.clone()]);
            lines.any(|line| !is_quiet(line))
        };
        let (old, new): (Vec<_>, Vec<_>) = look.by_main.iter().cloned().unzip();
        let has_words = is_loud(&self.base, &old) || is_loud(&self.main, &new);
        let mut lacks = look.added(until)?;
        lacks.removed = look.removed(&lacks.joined, until)?;
        if has_words {
            lacks.added.retain(|line| !is_quiet(line));
            lacks.removed.retain(|line| !is_quiet(line));
        }
        (Instant::now() < until).then_some(lacks)
    }
}

/// Where the lines are that one of the solution is made of, and that line itself
/// among the new ones.
struct Joined {
    base: usize,
    ours: usize,
    now: usize,
}

/// A place with all that is counted and compared only once.
struct Look<'a, 'b> {
    place: &'b Place<'a>,
    base: Counts<'a>,
    main: Counts<'a>,
    ours: Counts<'a>,
    /// What we have added, but not where main has made the same change.
    by_us: Counts<'a>,
    now: Counts<'a>,
    by_main: Vec<Gap>,
    our_gaps: Vec<Gap>,
    to_ours: Alignment,
    main_in_now: Alignment,
}

impl<'a, 'b> Look<'a, 'b> {
    fn new(place: &'b Place<'a>, until: Instant) -> Option<Self> {
        let [base, main, ours, now] =
            [&place.base, &place.main, &place.ours, &place.now].map(|lines| keys_of(lines));
        let by_main = aligned(&base, &main, until)?.gaps();
        let to_ours = aligned(&base, &ours, until)?;
        let changes: HashMap<Range<usize>, Range<usize>> = by_main.iter().cloned().collect();
        let is_same = |(old, new): &Gap| {
            let by_main = changes.get(old).map(|new| &main[new.clone()]);
            by_main == Some(&ours[new.clone()])
        };
        let our_gaps: Vec<Gap> = to_ours
            .gaps()
            .into_iter()
            .filter(|gap| !is_same(gap))
            .collect();
        let by_us = our_gaps.iter().flat_map(|(_, new)| &ours[new.clone()]);
        Some(Self {
            place,
            by_us: Counts::of(by_us.copied()),
            main_in_now: aligned(&main, &now, until)?,
            base: Counts::of(base),
            main: Counts::of(main),
            ours: Counts::of(ours),
            now: Counts::of(now),
            by_main,
            our_gaps,
            to_ours,
        })
    }

    /// How often a line has to be there at least, and may be there at most if main
    /// has deleted it.
    fn needed(&self, line: &[u8]) -> usize {
        self.main.get(line) + self.by_us.get(line)
    }

    /// The lines of main that aren't there, and those that stand for one of them.
    fn added(&self, until: Instant) -> Option<Lacks<'a>> {
        let mut new = vec![false; self.place.main.len()];
        for (_, place) in &self.by_main {
            new[place.clone()].fill(true);
        }
        let old = self.place.base.iter().zip(&self.to_ours.new);
        let moved_by_us = old.filter(|(_, ours)| ours.is_none());
        let moved_by_us: HashSet<&[u8]> = moved_by_us.map(|(line, _)| key(line)).collect();
        let mut few: HashMap<&[u8], usize> = HashMap::new();
        let lines = self.place.main.iter().map(|line| key(line));
        let lines = lines.enumerate().zip(&new).zip(&self.main_in_now.new);
        let mut missing = Vec::new();
        for (((at, line), is_new), now) in lines.clone() {
            let left = self.needed(line).saturating_sub(self.now.get(line));
            let left = few.entry(line).or_insert(left);
            // An old line can be there in another order than main has it.
            let is_other = !is_new && (*left > 0 || moved_by_us.contains(line));
            if now.is_none() && !is_other {
                *left = left.saturating_sub(1);
                missing.push(at);
            }
        }
        for (((at, line), is_new), now) in lines {
            let left = few.entry(line).or_default();
            if *is_new && now.is_some() && *left > 0 {
                *left -= 1;
                missing.push(at);
            }
        }
        missing.sort_unstable();
        self.without_joined(missing, &new, until)
    }

    fn removed(&self, joined: &Lines<'a>, until: Instant) -> Option<Lines<'a>> {
        let mut removed = Vec::new();
        let mut left: HashMap<&[u8], usize> = HashMap::new();
        let old = self.by_main.iter().flat_map(|(old, _)| old.clone());
        for at in old {
            let line = self.place.base[at];
            let many = self
                .now
                .get(key(line))
                .saturating_sub(self.needed(key(line)));
            let is_gone = self.main.get(key(line)) < self.base.get(key(line));
            let left = left.entry(key(line)).or_insert(many);
            if is_gone && *left > 0 {
                *left -= 1;
                removed.push(line);
            }
        }
        removed.extend(self.changed_by_us(joined, until)?);
        Some(removed)
    }

    /// Lines that main has deleted, but that we have changed: they are still there in
    /// our version, or in a new one that isn't `joined`.
    fn changed_by_us(&self, joined: &Lines<'a>, until: Instant) -> Option<Lines<'a>> {
        let sides = Sides {
            base: &self.place.base,
            main: &self.place.main,
            ours: &self.place.ours,
            by_main: &self.by_main,
            by_us: &self.our_gaps,
        };
        let all = sides.of_deleted(until)?;
        let ours = |at: &usize| self.place.ours[*at];
        let mut allowed = self.by_us.clone();
        for at in all.iter().flat_map(|versions| &versions.ours) {
            allowed.take(key(ours(at)));
        }
        let mut fresh = more_in(&self.fresh(), joined);
        let mut kept = Vec::new();
        let mut taken = Counts::default();
        for versions in &all {
            let mut is_there = false;
            for line in versions.ours.iter().map(ours) {
                let key = key(line);
                let needed = self.main.get(key) + allowed.get(key) + taken.get(key);
                if self.now.get(key) > needed {
                    taken.add([key]);
                    kept.push(line);
                    is_there = true;
                }
            }
            if !is_there {
                kept.extend(fresh.drain(..versions.count.min(fresh.len())));
            }
        }
        Some(kept)
    }

    /// The lines of the solution that no side has.
    fn fresh(&self) -> Lines<'a> {
        let known = [&self.place.base, &self.place.main, &self.place.ours];
        let known: HashSet<&[u8]> = known.into_iter().flatten().map(|line| key(line)).collect();
        let now = self.place.now.iter().copied();
        now.filter(|line| !known.contains(key(line))).collect()
    }

    /// `missing` has places in main. Each line of the solution can only stand for
    /// one of them, and each old one and each of ours can only be used for one.
    fn without_joined(
        &self,
        missing: Vec<usize>,
        new: &[bool],
        until: Instant,
    ) -> Option<Lacks<'a>> {
        let mut fresh = self.fresh();
        let mut used = [HashSet::new(), HashSet::new()];
        let mut lacks = Lacks::default();
        for at in missing {
            if Instant::now() >= until {
                return None;
            }
            let line = self.place.main[at];
            let joined = if new[at] && !is_quiet(line) && fresh.len() <= FEW {
                self.joined(at, &fresh, &used, until)
            } else {
                None
            };
            match joined {
                Some(Joined { base, ours, now }) => {
                    used[0].insert(base);
                    used[1].insert(ours);
                    lacks.joined.push(fresh.remove(now));
                    lacks.replaced.push(line);
                }
                None => lacks.added.push(line),
            }
        }
        Some(lacks)
    }

    /// Which of the new lines of the solution has this line of main and one of
    /// ours, if both sides have changed the same old line.
    fn joined(
        &self,
        at: usize,
        fresh: &[&'a [u8]],
        [used_base, used_ours]: &[HashSet<usize>; 2],
        until: Instant,
    ) -> Option<Joined> {
        let gap = self.by_main.partition_point(|(_, new)| new.end <= at);
        let (old, _) = self.by_main.get(gap)?;
        let after = self
            .our_gaps
            .partition_point(|(other, _)| other.end <= old.start);
        let (other, ours) = self.our_gaps.get(after)?;
        if other.start >= old.end || old.len() > FEW || ours.len() > FEW {
            return None;
        }
        let both = old.start.max(other.start)..old.end.min(other.end);
        let main = self.place.main[at];
        // One that is there by itself stands for nothing else.
        let is_left = |at: &usize| {
            let line = key(self.place.ours[*at]);
            !used_ours.contains(at) && self.now.get(line) < self.ours.get(line)
        };
        for base in both.filter(|at| !used_base.contains(at)) {
            for ours in ours.clone().filter(is_left) {
                if Instant::now() >= until {
                    return None;
                }
                let lines = (self.place.base[base], self.place.ours[ours]);
                let both = Both::of(lines.0, main, lines.1, until);
                let found = both.and_then(|both| {
                    let mut fresh = fresh.iter();
                    fresh.position(|now| Instant::now() < until && both.are_in(now))
                });
                if let Some(now) = found {
                    return Some(Joined { base, ours, now });
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
