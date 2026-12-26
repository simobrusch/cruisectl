//! The code of a test.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use super::leaves::leaves_early;
use super::scan::{Scan, start_of};
use super::statements::{is_idle, statements};
use super::whole::Whole;
use super::work;

/// How many bytes of an empty test its ID is made of. Never change it: accepted changes
/// would come back.
const IN_ID: usize = 1000;
/// How much longer a test can get and still be compared with the one before.
const MAX_GROWTH: usize = 4;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Body {
    /// Equal code has an equal print, whatever its format and comments.
    pub print: [u8; 32],
    pub tokens: usize,
    /// What it checks, as a sorted number for each assertion, with those of its
    /// parts. The collector finds them at the end.
    pub checks: Vec<u32>,
    /// The start of the code, if it does nothing.
    pub idle: Option<Rc<str>>,
    /// A number for each token, sorted, to find similar code. They are never
    /// saved, so another version of Rust may give others.
    words: Vec<u32>,
    /// The same for each line that has a word.
    lines: Vec<u32>,
}

/// What [`Body::new`] finds besides.
pub(super) struct Runs {
    /// The tokens of a return that comes too early.
    pub early: Option<(usize, usize)>,
    /// Blocks that never run.
    pub dead: Vec<(usize, usize)>,
}

impl Body {
    pub(super) fn new(scan: &Scan, whole: &Whole, (from, to): (usize, usize)) -> (Self, Runs) {
        let statements = statements(scan, from, to);
        let idle = is_idle(scan, &statements).then(|| start_of(scan.slice(from, to), IN_ID).into());
        let blocks = statements.iter().filter_map(|it| it.dead_block(scan));
        let runs = Runs {
            early: leaves_early(scan, &statements).map(|it| (it.from, it.to)),
            dead: blocks.collect(),
        };
        let body = Self {
            print: whole.print((from, to)),
            tokens: to.saturating_sub(from),
            checks: Vec::new(),
            idle,
            words: whole.words((from, to)),
            lines: whole.lines((from, to)),
        };
        (body, runs)
    }

    /// How much of both is the same, in percent, without regard to the order.
    /// Bodies of very different length are not compared: that would take long.
    pub(super) fn likeness(&self, other: &Self) -> usize {
        let (short, long) = (self.tokens.min(other.tokens), self.tokens.max(other.tokens));
        if 2 * short < long {
            return 0;
        }
        let common = common(&self.words, &other.words);
        100 * common / (short + long - common).max(1)
    }

    /// The words that this one has more often, each as a number.
    pub(super) fn new_words<'a>(&'a self, old: &'a Self) -> impl Iterator<Item = u32> + 'a {
        let mut others = old.words.iter().peekable();
        let is_new = move |number: &&u32| {
            while others.next_if(|other| other < number).is_some() {}
            others.next_if_eq(number).is_none()
        };
        self.words.iter().filter(is_new).copied()
    }

    pub(super) fn has_word(&self, number: u32) -> bool {
        self.words.binary_search(&number).is_ok()
    }

    /// How many percent of the lines are in a longer body too.
    pub(super) fn part_in(&self, longer: &Self) -> usize {
        if longer.tokens > MAX_GROWTH * self.tokens {
            return 0;
        }
        100 * common(&self.lines, &longer.lines) / self.lines.len().max(1)
    }
}

/// How many numbers are in both lists, which are sorted.
fn common(some: &[u32], others: &[u32]) -> usize {
    work::add(some.len() + others.len());
    let mut others = others.iter().peekable();
    let mut common = 0;
    for number in some {
        while others.next_if(|other| *other < number).is_some() {}
        common += usize::from(others.next_if_eq(&number).is_some());
    }
    common
}

pub(super) fn number(text: &str) -> u32 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    u32::try_from(hasher.finish() >> 32).unwrap_or(0)
}
