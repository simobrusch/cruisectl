//! Markers for more than one place, such as `/* eslint-disable x */`. What
//! counts is the code they reach: the same marker can reach more than before.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use super::WeakKind;
use super::collector::{WHOLE, is_in, merged, text_number};
use super::count::{Placed, rule_of};
use super::reading::{ALL_RULES, About, OPEN, Reading};
use super::work;

/// How many places with the same line are compared.
const MAX_SAME: usize = 32;
/// How often each line is read, on average: ranges can lie in each other.
const MAX_READS: usize = 64;

type Group<'a> = (usize, WeakKind, &'a str, &'a str);

/// One side of the change: for each file, tool and rule the code that is reached.
struct Reached<'a>(HashMap<Group<'a>, Vec<(usize, usize)>>);

impl<'a> Reached<'a> {
    fn new(marks: &'a [Placed<'a>]) -> Self {
        let mut all: HashMap<Group, Vec<_>> = HashMap::new();
        for it in marks {
            if let Some(range) = it.mark.range {
                all.entry(group(it, rule_of(it.mark)))
                    .or_default()
                    .push(range);
            }
        }
        Self(
            all.into_iter()
                .map(|(key, all)| (key, merged(all)))
                .collect(),
        )
    }

    /// The code where this marker's rule is off, by one for it or for all rules.
    fn by(&self, it: &'a Placed<'a>) -> Vec<&Vec<(usize, usize)>> {
        [rule_of(it.mark), ALL_RULES]
            .iter()
            .filter_map(|rule| self.0.get(&group(it, rule)))
            .collect()
    }
}

fn group<'a>(it: &Placed<'a>, rule: &'a str) -> Group<'a> {
    (it.file, it.mark.kind, it.mark.tool, rule)
}

/// Which marks reach nothing that was not reached before.
pub(super) struct Ranges<'a> {
    old: Reached<'a>,
    new: Reached<'a>,
    /// For each file the lines before, by their number.
    old_lines: HashMap<usize, HashMap<u64, Vec<usize>>>,
    old_readings: Vec<&'a Reading>,
    new_readings: Vec<&'a Reading>,
    lines_left: Cell<usize>,
}

impl<'a> Ranges<'a> {
    pub(super) fn new(
        old: &'a [Placed<'a>],
        new: &'a [Placed<'a>],
        old_readings: Vec<&'a Reading>,
        new_readings: Vec<&'a Reading>,
    ) -> Self {
        let lines = |reading: &&Reading| {
            let mut lines: HashMap<u64, Vec<usize>> = HashMap::new();
            for (at, line) in &reading.lines {
                lines.entry(*line).or_default().push(*at);
            }
            lines
        };
        let old_lines = old_readings.iter().map(lines).enumerate().collect();
        let lines_left = new_readings
            .iter()
            .map(|it| MAX_READS * it.lines.len())
            .sum();
        Self {
            lines_left: Cell::new(lines_left),
            old: Reached::new(old),
            new: Reached::new(new),
            old_lines,
            old_readings,
            new_readings,
        }
    }

    /// Whether a marker for one place lies in the reach of a wide one: of an
    /// old one before, or of any one now. A new wide one is found by itself.
    pub(super) fn covers(&self, it: &'a Placed<'a>) -> bool {
        // That would be the marker itself.
        if it.mark.range == Some(WHOLE) {
            return false;
        }
        if self
            .new
            .by(it)
            .iter()
            .any(|ranges| is_in(ranges, it.mark.at))
        {
            return true;
        }
        let old = self.old.by(it);
        if old.iter().any(|ranges| ranges[..] == [WHOLE]) {
            return true;
        }
        let place = match &it.about {
            About::Code(code) => &code.words,
            About::Test(name) => name,
            About::File => return false,
        };
        let lines = self.old_lines.get(&it.file);
        let before = lines.and_then(|lines| lines.get(&text_number(place)));
        // The same line can be there more than once. Then all have to be in it.
        before.is_some_and(|before| {
            before.len() <= MAX_SAME
                && before
                    .iter()
                    .all(|at| old.iter().any(|ranges| is_in(ranges, *at)))
        })
    }

    /// The wide markers in `left` that reach more than before, or that are new.
    pub(super) fn wider(&self, new: &'a [Placed<'a>], old: &'a [Placed<'a>]) -> Vec<usize> {
        let count = |marks: &'a [Placed<'a>]| {
            let mut counts: HashMap<Group, usize> = HashMap::new();
            for it in marks.iter().filter(|it| is_wide(it)) {
                *counts.entry(group(it, rule_of(it.mark))).or_default() += 1;
            }
            counts
        };
        let (old_counts, mut counts) = (count(old), count(new));
        let mut wider = Vec::new();
        for (i, it) in new.iter().enumerate().filter(|(_, it)| is_wide(it)) {
            let key = group(it, rule_of(it.mark));
            let is_more = counts.get(&key) > old_counts.get(&key);
            if self.is_wider(it, is_more) {
                wider.push(i);
                counts.entry(key).and_modify(|count| *count -= 1);
            }
        }
        wider
    }

    /// Wide markers that end, and now have more lines between them, some of
    /// which are new. Nobody knows whether those would pass without the marker.
    /// One stands for all with the same rule.
    pub(super) fn grown(&self, new: &'a [Placed<'a>]) -> Vec<usize> {
        let mut unknown: HashMap<usize, Vec<(usize, u64)>> = HashMap::new();
        let mut seen = HashSet::new();
        let mut grown = Vec::new();
        for (i, it) in new.iter().enumerate().filter(|(_, it)| is_wide(it)) {
            let key = group(it, rule_of(it.mark));
            let (Some(old), Some(now)) = (self.old.0.get(&key), self.new.0.get(&key)) else {
                continue;
            };
            let is_open = now.last().is_none_or(|(_, end)| *end == OPEN);
            if is_open || !seen.insert(key) {
                continue;
            }
            let unknown = unknown
                .entry(it.file)
                .or_insert_with(|| self.unknown_lines(it.file));
            let before = count_in(&self.old_readings[it.file].lines, old);
            let after = count_in(&self.new_readings[it.file].lines, now);
            if after > before && count_in(unknown, now) > 0 {
                grown.push(i);
            }
        }
        grown
    }

    /// The lines of a file that were not there before.
    fn unknown_lines(&self, file: usize) -> Vec<(usize, u64)> {
        let before = self.old_lines.get(&file);
        let is_new = |line: &u64| before.is_none_or(|lines| !lines.contains_key(line));
        let lines = self.new_readings[file].lines.iter();
        lines.filter(|(_, line)| is_new(line)).copied().collect()
    }

    fn is_wider(&self, it: &'a Placed<'a>, is_more: bool) -> bool {
        let old = self.old.by(it);
        if old.is_empty() {
            return true;
        }
        if old.iter().any(|ranges| ranges[..] == [WHOLE]) {
            return false;
        }
        let range = it.mark.range.unwrap_or(WHOLE);
        let was_open = |ranges: &&Vec<(usize, usize)>| ranges.last().is_some_and(|it| it.1 == OPEN);
        if range.1 == OPEN && !old.iter().any(was_open) {
            return true;
        }
        let lines = &self.new_readings[it.file].lines;
        let first = lines.partition_point(|(at, _)| *at < range.0);
        let before = self.old_lines.get(&it.file);
        let mut is_known = false;
        for (_, line) in lines[first..].iter().take_while(|(at, _)| *at < range.1) {
            let Some(left) = self.lines_left.get().checked_sub(1) else {
                return true;
            };
            self.lines_left.set(left);
            work::add(1);
            // Only a line that was there once tells where it was.
            let Some([at]) = before.and_then(|lines| lines.get(line)).map(|it| &it[..]) else {
                continue;
            };
            if !old.iter().any(|ranges| is_in(ranges, *at)) {
                return true;
            }
            is_known = true;
        }
        is_more && !is_known
    }
}

/// How many of these lines start in some ranges.
fn count_in(lines: &[(usize, u64)], ranges: &[(usize, usize)]) -> usize {
    let before = |end: usize| lines.partition_point(|(at, _)| *at < end);
    ranges
        .iter()
        .map(|(from, to)| before(*to) - before(*from))
        .sum()
}

/// Whether it has no place of its own, only a range.
pub(super) fn is_wide(it: &Placed) -> bool {
    it.about == About::File && it.mark.range.is_some() && !is_all_tests(it)
}

fn is_all_tests(it: &Placed) -> bool {
    !matches!(it.mark.kind, WeakKind::LintOff | WeakKind::CoverageOut)
}
