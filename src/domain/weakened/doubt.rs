//! What may keep an assertion from running, or hide that it fails: an `if`, a
//! loop, a `try`, a function that nobody calls.

use std::collections::{HashMap, HashSet};

use super::collector::first_and_last;
use super::python_lines::lines;
use super::scan::{Scan, Tongue};

/// How many parts are read before a block.
const MAX_HEAD: usize = 32;

/// Counts such blocks between an assertion and the start of its test.
pub(super) struct Doubts<'s, 'a> {
    scan: &'s Scan<'a>,
    /// Where the code of each test starts.
    tests: &'s HashSet<usize>,
    /// Where each name stands for the first and for the last time.
    uses: HashMap<&'a str, (usize, usize)>,
    /// The count for each bracket, or for the first token of each line of Python.
    known: HashMap<usize, usize>,
    /// The lines of Python.
    starts: Vec<usize>,
}

impl<'s, 'a> Doubts<'s, 'a> {
    pub(super) fn new(scan: &'s Scan<'a>, tests: &'s HashSet<usize>) -> Self {
        let mut doubts = Self {
            scan,
            tests,
            uses: HashMap::new(),
            known: HashMap::new(),
            starts: Vec::new(),
        };
        if !tests.is_empty() {
            doubts.uses = first_and_last(scan);
            if scan.tongue() == Tongue::Python {
                doubts.read_lines();
            }
        }
        doubts
    }

    /// How many are around the assertion that starts here.
    pub(super) fn around(&mut self, i: usize) -> usize {
        if self.tests.is_empty() {
            return 0;
        }
        if self.scan.tongue() == Tongue::Python {
            let line = self.starts.partition_point(|start| *start <= i);
            return line
                .checked_sub(1)
                .map_or(0, |line| self.known[&self.starts[line]]);
        }
        let mut open = vec![i];
        let mut count = 0;
        while let Some(next) = open.last().and_then(|&i| self.scan.outer(i)) {
            if self.tests.contains(&(next + 1)) {
                break;
            }
            if let Some(known) = self.known.get(&next) {
                count = *known;
                break;
            }
            open.push(next);
        }
        for at in open.into_iter().rev() {
            count += usize::from(self.is_doubtful(at));
            self.known.insert(at, count);
        }
        count
    }

    /// Whether what stands before a bracket or an assertion makes it doubtful.
    fn is_doubtful(&self, i: usize) -> bool {
        let scan = self.scan;
        if scan.code(i) == "(" {
            return matches!(scan.before(i), "catch_unwind" | "forEach");
        }
        let head = head(scan, i);
        let has = |sign: &str| head.iter().any(|&at| scan.code(at) == sign);
        match head.last().map_or("", |&at| scan.code(at)) {
            "if" | "else" | "match" | "switch" | "for" | "while" => return true,
            "try" => return scan.code(scan.skip(i)) == "catch",
            "#" if head.iter().any(|&at| scan.code(at + 1) == "cfg") => return true,
            _ => {}
        }
        // `ok && expect(...)`
        scan.tongue() == Tongue::Script && has("&")
            || function(scan, &head).is_some_and(|name| self.is_unused(name))
    }

    fn is_unused(&self, name: &str) -> bool {
        self.uses
            .get(name)
            .is_some_and(|(first, last)| first == last)
    }

    fn read_lines(&mut self) {
        let scan = self.scan;
        let mut open: Vec<(usize, usize)> = Vec::new();
        for line in lines(scan) {
            while open.pop_if(|(indent, _)| *indent >= line.indent).is_some() {}
            let around = open.last().map_or(0, |(_, count)| *count);
            let start = line.from + usize::from(scan.code(line.from) == "async");
            let is_doubtful = match scan.code(start) {
                "if" | "elif" | "else" | "match" | "for" | "while" | "try" => true,
                "with" => (start..line.to).any(|i| scan.code(i) == "suppress"),
                "def" => self.is_unused(scan.code(start + 1)),
                _ => false,
            };
            let is_test =
                scan.code(start) == "def" && (start..=line.to).any(|i| self.tests.contains(&i));
            let count = if is_test {
                0
            } else {
                around + usize::from(is_doubtful)
            };
            open.push((line.indent, count));
            self.known.insert(line.from, count);
            self.starts.push(line.from);
        }
    }
}

/// The parts of a statement before a token, from the last to the first one.
fn head(scan: &Scan, i: usize) -> Vec<usize> {
    let mut head = Vec::new();
    let mut at = i;
    while let Some(last) = at.checked_sub(1).filter(|_| head.len() < MAX_HEAD) {
        let other = scan.partner(last);
        let is_condition = || {
            let word = other.map_or("", |open| scan.before(open));
            scan.code(last) == ")" && matches!(word, "if" | "for" | "while")
        };
        let ends = match scan.tongue() {
            Tongue::Go => scan.is_first(at),
            Tongue::Script => scan.is_first(at) && !is_condition() || scan.code(last) == ";",
            _ => scan.code(last) == ";",
        };
        // A bracket that is open is around the statement.
        if ends || matches!(scan.code(last), "}" | ",") || other.is_some_and(|it| it > last) {
            break;
        }
        at = other.unwrap_or(last);
        head.push(at);
    }
    head
}

/// The name of the function whose code follows this head.
fn function<'a>(scan: &Scan<'a>, head: &[usize]) -> Option<&'a str> {
    let find = |sign: &str| head.iter().rev().copied().find(|&at| scan.code(at) == sign);
    if scan.tongue() == Tongue::Rust
        && let Some(at) = find("fn")
    {
        return Some(scan.code(at + 1));
    }
    let is_function = match scan.tongue() {
        Tongue::Rust => find("|").is_some(),
        Tongue::Go => find("func").is_some(),
        Tongue::Java => head
            .first()
            .is_some_and(|&at| scan.code(at) == ">" && scan.before(at) == "-"),
        _ => false,
    };
    let at = find("=").filter(|_| is_function)?;
    let name = at.checked_sub(1 + usize::from(scan.before(at) == ":"))?;
    scan.is_word(name).then(|| scan.code(name))
}
