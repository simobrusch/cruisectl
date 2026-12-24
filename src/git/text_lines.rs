//! Compares texts line by line.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use super::hunks::{Part, lines};

/// How often each line is in a text, whatever the space in it looks like.
#[derive(Clone, Debug, Default)]
pub(super) struct Counts(HashMap<Vec<u8>, usize>);

impl Counts {
    pub fn of(lines: &[&[u8]]) -> Self {
        let mut counts = HashMap::new();
        for line in lines {
            *counts.entry(plain(line)).or_default() += 1;
        }
        Self(counts)
    }

    pub fn of_text(text: &[u8]) -> Self {
        Self::of(&lines(text))
    }

    pub fn get(&self, plain: &[u8]) -> usize {
        self.0.get(plain).copied().unwrap_or(0)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Vec<u8>, usize)> {
        self.0.iter().map(|(line, count)| (line, *count))
    }
}

/// The line without the space around it, and with one space for more of them.
pub(super) fn plain(line: &[u8]) -> Vec<u8> {
    let words = line.split(u8::is_ascii_whitespace);
    let words: Vec<&[u8]> = words.filter(|word| !word.is_empty()).collect();
    words.join(&b' ')
}

/// Names, numbers and all that isn't English. Not brackets and other signs.
pub(super) fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii();
    let words = line.split(move |byte| !is_word(byte));
    words.filter(|word| !word.is_empty())
}

/// The words, and signs that change what a line does, such as `!` and `..`.
pub(super) fn tokens(line: &[u8]) -> Vec<&[u8]> {
    let is_sign = |byte: &u8| b"+-*/%<>=!&|^~?.".contains(byte);
    let signs = line.split(move |byte| !is_sign(byte));
    words(line)
        .chain(signs.filter(|sign| !sign.is_empty()))
        .collect()
}

pub(super) fn has_words(line: &[u8]) -> bool {
    words(line).next().is_some()
}

/// Those lines of `new` that `old` doesn't have, or not so often.
pub(super) fn more_in<'a>(new: &[&'a [u8]], old: &[&[u8]]) -> Vec<&'a [u8]> {
    let mut left: HashMap<&[u8], usize> = HashMap::new();
    for line in old {
        *left.entry(line).or_default() += 1;
    }
    let is_more = |line: &&&[u8]| match left.get_mut(**line) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    };
    new.iter().filter(is_more).copied().collect()
}

/// Where two texts differ: the lines of the old one, and those of the new one in
/// their place. `None` if it would take too long.
pub(super) fn differences<T: Ord + std::hash::Hash>(
    old: &[T],
    new: &[T],
    until: Instant,
) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    let found = capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(until));
    // After that, it only tells that all is different.
    if Instant::now() >= until {
        return None;
    }
    let mut gaps: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for change in found {
        if matches!(change, DiffOp::Equal { .. }) {
            continue;
        }
        let (old, new) = (change.old_range(), change.new_range());
        match gaps.last_mut() {
            Some((before, after)) if before.end == old.start && after.end == new.start => {
                before.end = old.end;
                after.end = new.end;
            }
            _ => gaps.push((old, new)),
        }
    }
    Some(gaps)
}

/// Where the solution of each conflict is in a text: all that is between the
/// lines before and after it that are still there.
pub(super) fn regions(
    parts: &[Part<'_>],
    now: &[&[u8]],
    until: Instant,
) -> Option<Vec<Range<usize>>> {
    // `None` stands for a conflict, and is like no line.
    let mut known = Vec::new();
    for part in parts {
        match part {
            Part::Clean(lines) => known.extend(lines.iter().copied().map(Some)),
            Part::Conflict(_) => known.push(None),
        }
    }
    let now: Vec<Option<&[u8]>> = now.iter().copied().map(Some).collect();
    let gaps = differences(&known, &now, until)?;
    let conflicts = known.iter().enumerate().filter(|(_, line)| line.is_none());
    let regions = conflicts.filter_map(|(at, _)| {
        let gap = gaps.iter().find(|(old, _)| old.contains(&at));
        gap.map(|(_, new)| new.clone())
    });
    Some(regions.collect())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::{Hunk, lines};
    use super::*;

    #[test]
    fn space_makes_no_difference_but_words_do() {
        let counts = Counts::of(&lines(b"  a  b\r\n\ta b\nab\n"));
        assert_eq!((counts.get(b"a b"), counts.get(b"ab")), (2, 1));
        let found: Vec<&[u8]> = words("fn a_1(é) }".as_bytes()).collect();
        assert_eq!(found, [&b"fn"[..], b"a_1", "é".as_bytes()]);
        assert!(!has_words(b"}); // --"));
        assert_eq!(tokens(b"!a <= (b)"), [&b"a"[..], b"b", b"!", b"<="]);
        assert_eq!(tokens(b"..a"), [&b"a"[..], b".."]);
    }

    #[test]
    fn a_line_counts_as_often_as_it_is_there() {
        let more = more_in(&lines(b"a\nb\na\na"), &lines(b"a\nc"));
        assert_eq!(more, [&b"b"[..], b"a", b"a"]);
    }

    #[test]
    fn neighbors_that_differ_are_one_place() {
        let soon = Instant::now() + Duration::from_secs(60);
        let (old, new) = (lines(b"1\n2\n3\n4\n5"), lines(b"1\nx\ny\n4\n5\n6"));
        let found = differences(&old, &new, soon);
        assert_eq!(found, Some(vec![(1..3, 1..3), (5..5, 5..6)]));
        assert_eq!(differences(&old, &new, Instant::now()), None);
    }
    #[test]
    fn a_solution_is_between_the_lines_around_it() {
        let soon = Instant::now() + Duration::from_secs(60);
        let conflict = || Part::Conflict(Hunk::default());
        let clean = |text| Part::Clean(lines(text));
        let parts = [clean(b"1\n2"), conflict(), clean(b"3"), conflict()];
        let found = regions(&parts, &lines(b"0\n1\n2\na\nb\n3"), soon);
        assert_eq!(found, Some(vec![3..5, 6..6]));
    }
}
