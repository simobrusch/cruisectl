//! The content of a whole file, read once. Tests can lie in each other, so the
//! same code belongs to many of them.

use std::hash::{Hash, Hasher};

use super::body::number;
use super::digest::Digest;
use super::helpers::sounds_like_check;
use super::scan::Scan;

pub(super) struct Whole {
    /// The content of all tokens, each with its length before it.
    bytes: Vec<u8>,
    /// Where each token starts in them.
    starts: Vec<usize>,
    /// A number for each token.
    numbers: Vec<u32>,
    /// The tokens that start a line, and those that are words.
    lines: Vec<usize>,
    words: Vec<usize>,
    /// Calls of functions that sound like a check.
    calls: Vec<(usize, u32)>,
}

impl Whole {
    pub(super) fn new(scan: &Scan, is_assertion: fn(&Scan, usize) -> bool) -> Self {
        let len = scan.tokens.len();
        let mut whole = Self {
            bytes: Vec::new(),
            starts: vec![0],
            numbers: Vec::with_capacity(len),
            lines: Vec::new(),
            words: Vec::new(),
            calls: Vec::new(),
        };
        for i in 0..len {
            let content = scan.content(i);
            if !scan.is_last_comma(i) {
                let length = u64::try_from(content.len()).unwrap_or(u64::MAX);
                whole.bytes.extend(length.to_be_bytes());
                whole.bytes.extend(content.as_bytes());
            }
            whole.starts.push(whole.bytes.len());
            whole.numbers.push(number(&content));
            whole.lines.extend(scan.is_first(i).then_some(i));
            whole.words.extend(scan.is_word(i).then_some(i));
            if sounds_like_check(scan, i) && !is_assertion(scan, i) {
                whole.calls.push((i, number(scan.code(i))));
            }
        }
        whole
    }

    /// Equal code has an equal print, whatever its format and comments.
    pub(super) fn print(&self, (from, to): (usize, usize)) -> [u8; 32] {
        let bytes = &self.bytes[self.starts[from]..self.starts[to]];
        Digest::default().with(bytes).finish()
    }

    /// The numbers of the tokens, sorted.
    pub(super) fn words(&self, (from, to): (usize, usize)) -> Vec<u32> {
        let mut words = self.numbers[from..to].to_vec();
        words.sort_unstable();
        words
    }

    /// A number for each line that has a word, sorted.
    pub(super) fn lines(&self, (from, to): (usize, usize)) -> Vec<u32> {
        let starts = between(&self.lines, |i| *i, (from + 1, to));
        let starts = [from].into_iter().chain(starts.iter().copied());
        let ends = starts.clone().skip(1).chain([to]);
        let mut lines: Vec<u32> = starts
            .zip(ends)
            .filter(|range| !between(&self.words, |i| *i, *range).is_empty())
            .map(|(from, to)| {
                let mut hasher = std::hash::DefaultHasher::new();
                self.numbers[from..to].hash(&mut hasher);
                u32::try_from(hasher.finish() >> 32).unwrap_or(0)
            })
            .collect();
        lines.sort_unstable();
        lines
    }

    pub(super) fn calls(&self, range: (usize, usize)) -> Vec<u32> {
        let calls = between(&self.calls, |(i, _)| *i, range);
        calls.iter().map(|(_, number)| *number).collect()
    }
}

/// The part of a sorted list that lies in a range of tokens.
fn between<T>(list: &[T], at: fn(&T) -> usize, (from, to): (usize, usize)) -> &[T] {
    let first = list.partition_point(|it| at(it) < from);
    let end = list.partition_point(|it| at(it) < to);
    &list[first..end.max(first)]
}
