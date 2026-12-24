//! Compares texts line by line.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// What counts of a line. The space at its start can matter as much as a word,
/// but that at its end doesn't.
pub(super) fn key(line: &[u8]) -> &[u8] {
    line.trim_ascii_end()
}

/// Brackets, commas and space say nothing about who wrote them.
pub(super) fn is_quiet(line: &[u8]) -> bool {
    let is_quiet = |byte: &u8| byte.is_ascii_whitespace() || b"()[]{},".contains(byte);
    line.iter().all(is_quiet)
}

/// Where each name, number and sign is.
pub(super) fn token_places(line: &[u8]) -> Vec<Range<usize>> {
    let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii();
    let mut start = 0;
    let parts = line.chunk_by(|one, other| is_word(one) && is_word(other));
    let places = parts.map(|part| {
        start += part.len();
        start - part.len()..start
    });
    places
        .filter(|place| !line[place.start].is_ascii_whitespace())
        .collect()
}

pub(super) fn tokens(line: &[u8]) -> Vec<&[u8]> {
    let places = token_places(line).into_iter();
    places.map(|place| &line[place]).collect()
}

/// How often each one is there.
#[derive(Clone, Debug, Default)]
pub(super) struct Counts<'a>(HashMap<&'a [u8], usize>);

impl<'a> Counts<'a> {
    pub fn of(all: impl IntoIterator<Item = &'a [u8]>) -> Self {
        let mut counts = Self::default();
        counts.add(all);
        counts
    }

    /// Those of `lines` as they count.
    pub fn of_lines(lines: &[&'a [u8]]) -> Self {
        Self::of(lines.iter().map(|line| key(line)))
    }

    pub fn add(&mut self, all: impl IntoIterator<Item = &'a [u8]>) {
        for one in all {
            *self.0.entry(one).or_default() += 1;
        }
    }

    pub fn get(&self, one: &[u8]) -> usize {
        self.0.get(one).copied().unwrap_or(0)
    }

    /// One less from now on. Returns how many there were.
    pub fn take(&mut self, one: &[u8]) -> usize {
        let Some(count) = self.0.get_mut(one) else {
            return 0;
        };
        let before = *count;
        *count = before.saturating_sub(1);
        before
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'a [u8], usize)> {
        self.0.iter().map(|(one, count)| (*one, *count))
    }
}

/// Those lines of `new` that `old` doesn't have, or not so often.
pub(super) fn more_in<'a>(new: &[&'a [u8]], old: &[&[u8]]) -> Vec<&'a [u8]> {
    let mut left = Counts::of_lines(old);
    let new = new.iter().copied();
    new.filter(|line| left.take(key(line)) == 0).collect()
}

/// Which line or token of one text is which one of another text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Alignment {
    /// For each old one, the place of the new one.
    pub new: Vec<Option<usize>>,
    /// For each new one, the place of the old one.
    pub old: Vec<Option<usize>>,
}

/// Where two texts differ: the old ones, and the new ones in their place.
pub(super) type Gap = (Range<usize>, Range<usize>);

/// `None` if it would take too long.
pub(super) fn aligned(old: &[&[u8]], new: &[&[u8]], until: Instant) -> Option<Alignment> {
    let [in_old, in_new] = [old, new].map(|all| Counts::of(all.iter().copied()));
    // One that only one text has can't be the same as any other, and without them
    // the search is much faster.
    let shared = |all: &[&[u8]], other: &Counts<'_>| {
        let all = all.iter().enumerate();
        let shared = all.filter(|(_, one)| other.get(one) > 0);
        shared.map(|(at, _)| at).collect::<Vec<usize>>()
    };
    let (old_at, new_at) = (shared(old, &in_new), shared(new, &in_old));
    let mut names: HashMap<&[u8], usize> = HashMap::new();
    let mut name = |one| {
        let next = names.len();
        *names.entry(one).or_insert(next)
    };
    let old_names: Vec<usize> = old_at.iter().map(|at| name(old[*at])).collect();
    let new_names: Vec<usize> = new_at.iter().map(|at| name(new[*at])).collect();
    let found = capture_diff_slices_deadline(Algorithm::Myers, &old_names, &new_names, Some(until));
    // After that, it only tells that all is different.
    if Instant::now() >= until {
        return None;
    }
    let mut alignment = Alignment {
        new: vec![None; old.len()],
        old: vec![None; new.len()],
    };
    for same in found {
        if matches!(same, DiffOp::Equal { .. }) {
            for (one, other) in same.old_range().zip(same.new_range()) {
                let (one, other) = (old_at[one], new_at[other]);
                alignment.new[one] = Some(other);
                alignment.old[other] = Some(one);
            }
        }
    }
    Some(alignment)
}

impl Alignment {
    pub fn gaps(&self) -> Vec<Gap> {
        let mut gaps = Vec::new();
        let (mut old, mut new) = (0, 0);
        let same = self.new.iter().enumerate();
        let same = same.filter_map(|(at, new)| Some((at, (*new)?)));
        let end = (self.new.len(), self.old.len());
        for (next_old, next_new) in same.chain([end]) {
            if (old, new) != (next_old, next_new) {
                gaps.push((old..next_old, new..next_new));
            }
            (old, new) = (next_old + 1, next_new + 1);
        }
        gaps
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::lines;
    use super::*;

    #[test]
    fn space_counts_at_the_start_only() {
        assert_eq!(key(b"\ta b \t\r"), b"\ta b");
        assert!(is_quiet(b"  }, )\r") && is_quiet(b""));
        assert!(!is_quiet(b"---") && !is_quiet(b"};"));
    }

    #[test]
    fn each_sign_is_a_token() {
        let found = tokens("# é_1 <=b(".as_bytes());
        let expected = [&b"#"[..], "é_1".as_bytes(), b"<", b"=", b"b", b"("];
        assert_eq!(found, expected);
    }

    #[test]
    fn a_line_counts_as_often_as_it_is_there() {
        let more = more_in(&lines(b"a\nb\na\na"), &lines(b"a \r\nc"));
        assert_eq!(more, [&b"b"[..], b"a", b"a"]);
    }

    #[test]
    fn neighbors_that_differ_are_one_place() {
        let soon = Instant::now() + Duration::from_secs(60);
        let (old, new) = (lines(b"1\n2\n3\n4\n5"), lines(b"1\nx\ny\n4\n5\n6"));
        let found = aligned(&old, &new, soon).expect("in time");
        assert_eq!(found.gaps(), [(1..3, 1..3), (5..5, 5..6)]);
        assert_eq!(found.old, [Some(0), None, None, Some(3), Some(4), None]);
        assert_eq!(aligned(&old, &new, Instant::now()), None);
    }
}
