//! The lines that differ in two texts, ready to be shown.

use std::collections::HashMap;

use super::reading::extension;
use super::tree::has;
use super::{ChangedLine, LinePart};

/// How many characters a line can have and still be shown for sure.
const MAX_SHOWN: usize = 300;
/// Of a longer line, how many at its start, around the first difference and at its
/// end.
const MAX_PART: usize = 100;
/// How far a line can be from the one that it belongs to.
const MAX_ABOVE: usize = 5000;

#[derive(Default)]
pub(super) struct Difference {
    pub lines: Vec<ChangedLine>,
    pub hidden_old: usize,
    pub hidden_new: usize,
}

/// At most `max` changed lines, and how many more there are. A long line is shown whole if
/// there is `room` for all its characters, and takes them from there. If there are too many,
/// both sides get half of the places, or what the other one doesn't need: nobody can
/// judge a change without what is new.
///
/// Every line that isn't the same on both sides counts, also one that only moved. The
/// time is in line with the size, so the difference isn't always the shortest one.
pub(super) fn changed_lines(
    path: &str,
    [was, now]: [&str; 2],
    max: usize,
    room: &mut usize,
) -> Difference {
    let [old, new] = [was, now].map(lines);
    let mut gaps = Vec::new();
    let (mut old_at, mut new_at) = (0, 0);
    let end = [(old.len(), new.len())];
    for (old_end, new_end) in anchors(&old, &new).into_iter().chain(end) {
        let gap = (&old[old_at..old_end], &new[new_at..new_end]);
        let is_same = |(one, other): &(&&str, &&str)| one == other;
        let start = gap.0.iter().zip(gap.1).take_while(is_same).count();
        let rest = (&gap.0[start..], &gap.1[start..]);
        let pairs = rest.0.iter().rev().zip(rest.1.iter().rev());
        let end = pairs.take_while(is_same).count();
        let gone = &rest.0[..rest.0.len() - end];
        let added = &rest.1[..rest.1.len() - end];
        gaps.push(([old_at + start, new_at + start], [gone, added]));
        (old_at, new_at) = (old_end, new_end);
    }
    let count = |side: usize| gaps.iter().map(|(_, lines)| lines[side].len()).sum();
    let [all_old, all_new]: [usize; 2] = [count(0), count(1)];
    let max_old = all_old.min((max / 2).max(max.saturating_sub(all_new)));
    let max_new = all_new.min(max - max_old);
    let mut found = Found {
        lines: Vec::new(),
        left: [max_old, max_new],
        room,
        has_sections: has("cfg coveragerc ini toml", extension(path)),
    };
    for ([old_at, new_at], [gone, added]) in gaps {
        found.add(false, &old, old_at, [gone, added]);
        found.add(true, &new, new_at, [added, gone]);
    }
    Difference {
        lines: found.lines,
        hidden_old: all_old - max_old,
        hidden_new: all_new - max_new,
    }
}

/// Only `\n` ends a line, so that any other line end is seen.
fn lines(text: &str) -> Vec<&str> {
    match text.strip_suffix('\n').unwrap_or(text) {
        "" if text.is_empty() => Vec::new(),
        text => text.split('\n').collect(),
    }
}

struct Found<'r> {
    lines: Vec<ChangedLine>,
    /// How many old and how many new lines may still be shown.
    left: [usize; 2],
    /// How many characters of long lines have room.
    room: &'r mut usize,
    /// Whether a line belongs to the last `[name]` above it.
    has_sections: bool,
}

impl Found<'_> {
    /// `all` are the lines of that side, and `others` those that stood instead.
    fn add(&mut self, is_new: bool, all: &[&str], start: usize, [lines, others]: [&[&str]; 2]) {
        let left = &mut self.left[usize::from(is_new)];
        let shown = lines.len().min(*left);
        *left -= shown;
        let mut last = None;
        for (at, line) in lines[..shown].iter().enumerate() {
            let other = others.get(at).copied().unwrap_or(line);
            let same = line.chars().zip(other.chars());
            let difference = same.take_while(|(one, other)| one == other).count();
            let above = self.above(&all[..start + at], line);
            self.lines.push(ChangedLine {
                is_new,
                number: u32::try_from(start + at + 1).unwrap_or(u32::MAX),
                below: above
                    .filter(|above| last != Some(*above))
                    .map(|above| shortened(above, 0, &mut 0)),
                parts: shortened(line, difference, self.room),
            });
            last = above;
        }
    }

    /// The line that says what this one belongs to.
    fn above<'t>(&self, before: &[&'t str], line: &str) -> Option<&'t str> {
        if self.has_sections && line.starts_with('[') {
            return None;
        }
        let indent = |line: &str| line.len() - line.trim_start().len();
        let own = indent(line);
        let is_above = |above: &&&str| {
            if self.has_sections {
                above.starts_with('[')
            } else {
                !above.trim().is_empty() && indent(above) < own
            }
        };
        let mut before = before.iter().rev().take(MAX_ABOVE);
        before.find(is_above).copied()
    }
}

/// A long line without room as its start, the place around `difference`, and its end.
fn shortened(line: &str, difference: usize, room: &mut usize) -> Vec<LinePart> {
    let chars: Vec<char> = line.chars().collect();
    let end = chars.len();
    let is_long = end > MAX_SHOWN;
    let rest = room.checked_sub(end).filter(|_| is_long);
    *room = rest.unwrap_or(*room);
    if !is_long || rest.is_some() {
        return vec![LinePart {
            skipped: 0,
            text: visible(line),
        }];
    }
    let around = difference.min(end).saturating_sub(MAX_PART / 3);
    let ranges = [0..MAX_PART, around..around + MAX_PART, end - MAX_PART..end];
    let mut parts: Vec<LinePart> = Vec::new();
    let mut shown = 0;
    for range in ranges {
        let start = range.start.max(shown);
        let stop = range.end.min(end).max(start);
        let text = visible(&chars[start..stop].iter().collect::<String>());
        match parts.last_mut() {
            Some(last) if start == shown => last.text += &text,
            _ => parts.push(LinePart {
                skipped: start - shown,
                text,
            }),
        }
        shown = stop;
    }
    parts
}

/// Characters that nobody sees, or that turn the text around, as `\u{…}`.
pub(super) fn visible(text: &str) -> String {
    let show = |c: char| {
        let is_unseen = matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}'
            | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}');
        match c {
            ' ' => " ".into(),
            '\t' => "    ".into(),
            _ if c.is_control() || c.is_whitespace() || is_unseen => c.escape_unicode().to_string(),
            _ => c.to_string(),
        }
    };
    text.chars().map(show).collect()
}

/// Lines that are there exactly once on both sides, as many as possible in the
/// same order.
fn anchors(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let mut places: HashMap<&str, [Option<usize>; 2]> = HashMap::new();
    let mut twice: HashMap<&str, bool> = HashMap::new();
    for (side, lines) in [old, new].into_iter().enumerate() {
        for (at, line) in lines.iter().enumerate() {
            let known = places.entry(line).or_default()[side].replace(at);
            *twice.entry(line).or_default() |= known.is_some();
        }
    }
    let pairs = old
        .iter()
        .enumerate()
        .filter_map(|(at, line)| match places[line] {
            [Some(_), Some(other)] if !twice[line] => Some((at, other)),
            _ => None,
        });
    longest_rise(&pairs.collect::<Vec<_>>())
}

/// The longest part of the pairs in which the second numbers rise.
fn longest_rise(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // For each length, the pair with the lowest end, and what comes before it.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (at, (_, number)) in pairs.iter().enumerate() {
        let length = ends.partition_point(|end| pairs[*end].1 < *number);
        before.push(length.checked_sub(1).map(|length| ends[length]));
        if length == ends.len() {
            ends.push(at);
        } else {
            ends[length] = at;
        }
    }
    let mut next = ends.last().copied();
    let mut found = Vec::with_capacity(ends.len());
    while let Some(at) = next {
        found.push(pairs[at]);
        next = before[at];
    }
    found.reverse();
    found
}
