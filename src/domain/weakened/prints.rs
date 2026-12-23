//! Recognizes the code that a marker is for, so that it can move to another
//! file together with its marker.

use super::collector::text_number;
use super::reading::{Code, OPEN, Start};
use super::scan::{Scan, Tongue};

/// How many parts are walked through to find where some code ends.
const MAX_PARTS: usize = 256;

/// A prime number, so that a sum depends on all that is in it.
const PRIME: u128 = (1 << 61) - 1;
const BASE: u128 = 0x1234_5678_9abc_def1;

/// Numbers for any range of tokens, each in one step.
pub(super) struct Prints {
    /// The number of all tokens up to one, and how many count for it.
    sums: Vec<(u128, usize)>,
    /// `BASE` to the power of each count.
    powers: Vec<u128>,
}

impl Prints {
    pub(super) fn new(scan: &Scan) -> Self {
        let mut sums = vec![(0, 0)];
        let mut powers = vec![1];
        let (mut sum, mut power) = (0, 1);
        for i in 0..scan.tokens.len() {
            if !scan.is_last_comma(i) {
                let number = u128::from(text_number(&scan.content(i)));
                sum = (sum * BASE + number) % PRIME;
                power = power * BASE % PRIME;
                powers.push(power);
            }
            sums.push((sum, powers.len() - 1));
        }
        Self { sums, powers }
    }

    /// Equal code has an equal number, whatever its format and comments. Without
    /// any code there is nothing to recognize.
    fn of(&self, (from, to): (usize, usize)) -> Option<u64> {
        let ((before, start), (all, end)) = (self.sums.get(from)?, self.sums.get(to)?);
        let length = end.checked_sub(*start).filter(|length| *length > 0)?;
        let shifted = before * self.powers.get(length)? % PRIME;
        u64::try_from((all + PRIME - shifted) % PRIME).ok()
    }

    /// The code that starts here.
    pub(super) fn code(&self, scan: &Scan, start: Start) -> Option<Code> {
        let (Start::Item(from) | Start::Line(from) | Start::Range((from, _))) = start;
        if from >= scan.tokens.len() {
            return None;
        }
        let range = match start {
            Start::Item(from) => (from, item_end(scan, from)?),
            Start::Line(from) => (from, line_end(scan, from)?),
            Start::Range((from, OPEN)) => (from, scan.tokens.len()),
            Start::Range(range) => range,
        };
        let print = self.of(range)?;
        Some(Code { range, print })
    }
}

/// Where the function, type or statement ends that starts here. `None` if it is
/// very long.
fn item_end(scan: &Scan, from: usize) -> Option<usize> {
    const ITEMS: [&str; 10] = [
        "fn",
        "struct",
        "enum",
        "impl",
        "mod",
        "trait",
        "union",
        "class",
        "interface",
        "macro_rules",
    ];
    let (mut is_item, mut angles) = (false, 0_usize);
    let mut i = from;
    for _ in 0..MAX_PARTS {
        let sign = scan.code(i);
        match sign {
            ";" => return Some(i + 1),
            ")" | "]" | "}" => return Some(i),
            "," if angles == 0 => return Some(i),
            "<" => angles += 1,
            ">" => angles = angles.saturating_sub(1),
            _ => is_item |= ITEMS.contains(&sign),
        }
        if i >= scan.tokens.len() {
            return Some(i);
        }
        i = scan.skip(i);
        // `let a = b { c }.d();` goes on, but no function does.
        let goes_on = !scan.is_first(i) || matches!(scan.code(i), "." | "?" | "else");
        if sign == "{" && (is_item || !goes_on) {
            return Some(i);
        }
    }
    None
}

/// The end of a line, or of the block that starts on it.
fn line_end(scan: &Scan, from: usize) -> Option<usize> {
    let line = scan.line(from);
    let mut end = from;
    for _ in 0..MAX_PARTS {
        if end >= scan.tokens.len() || scan.tokens[end].line != line {
            break;
        }
        end = scan.skip(end);
    }
    let is_block = scan.tongue() == Tongue::Python && scan.before(end) == ":";
    if !is_block {
        return Some(end);
    }
    let column = scan.column(from);
    for _ in 0..MAX_PARTS {
        if end >= scan.tokens.len() || scan.is_first(end) && scan.column(end) <= column {
            return Some(end);
        }
        end = scan.skip(end);
    }
    None
}

/// The functions of a file and whatever else is not in some other code, in their
/// order.
pub(super) fn top_level(scan: &Scan) -> Vec<(usize, usize)> {
    if scan.tongue() == Tongue::Python {
        let is_start =
            |i: &usize| scan.is_first(*i) && scan.outer(*i).is_none() && scan.column(*i) == 0;
        let starts: Vec<_> = (0..scan.tokens.len()).filter(is_start).collect();
        let ends = starts.iter().skip(1).copied().chain([scan.tokens.len()]);
        return starts.iter().copied().zip(ends).collect();
    }
    let is_block = |i: &usize| scan.code(*i) == "{" && scan.outer(*i).is_none();
    let blocks = (0..scan.tokens.len()).filter(is_block);
    blocks
        .map(|open| (line_start(scan, open), scan.skip(open)))
        .collect()
}

/// The first token of the line on which the head of a block starts.
fn line_start(scan: &Scan, open: usize) -> usize {
    let mut i = open;
    for _ in 0..MAX_PARTS {
        if i == 0 || scan.is_first(i) {
            break;
        }
        i -= 1;
        i = scan.partner(i).filter(|other| *other < i).unwrap_or(i);
    }
    i
}
