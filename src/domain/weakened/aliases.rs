//! Other names for the functions that make tests, as in
//! `const later = it.skip`.

use std::collections::HashMap;

use super::call::{Base, SKIPS};
use super::collector::is_in;
use super::scan::Scan;

/// How many tokens behind a `=` are read.
const MAX_VALUE: usize = 64;
/// How many names one import can have.
const MAX_NAMES: usize = 200;

/// Packages that have such functions.
const LIBRARIES: [&str; 9] = [
    "vitest",
    "jest",
    "node:test",
    "bun:test",
    "playwright",
    "mocha",
    "jasmine",
    "ava",
    "tap",
];

/// What a name stands for.
pub(super) struct Alias<'a> {
    pub base: Base,
    pub words: Vec<(&'a str, usize)>,
    /// The choice between two functions, if it is one.
    pub condition: Option<(usize, usize)>,
}

#[derive(Default)]
pub(super) struct Aliases<'a> {
    names: HashMap<&'a str, Alias<'a>>,
    /// Where they are defined.
    ranges: Vec<(usize, usize)>,
    /// Whether it imports something from a library for tests.
    pub has_library: bool,
}

impl<'a> Aliases<'a> {
    pub(super) fn of(scan: &Scan<'a>) -> Self {
        let mut aliases = Self::default();
        for i in 0..scan.tokens.len() {
            match scan.code(i) {
                "import" => aliases.import(scan, i),
                "const" | "let" | "var" if scan.code(i + 1) == "{" => {
                    aliases.require(scan, i + 1);
                    aliases.parts(scan, i + 1);
                }
                "const" | "let" | "var" => aliases.value(scan, i + 1),
                _ => {}
            }
        }
        aliases
    }

    pub(super) fn get(&self, name: &str) -> Option<&Alias<'a>> {
        self.names.get(name)
    }

    pub(super) fn is_defined_at(&self, i: usize) -> bool {
        is_in(&self.ranges, i)
    }

    fn add(&mut self, name: &'a str, alias: Alias<'a>) {
        self.names.insert(name, alias);
    }

    /// `import { skip as later } from 'node:test'`
    fn import(&mut self, scan: &Scan<'a>, at: usize) {
        let Some(open) = (at + 1..at + 5).find(|&i| scan.code(i) == "{") else {
            return;
        };
        let (from, to) = scan.inside(open);
        let is_library = is_library(scan.text(to + 2));
        self.has_library |= is_library;
        if scan.code(to + 1) != "from" || !is_library {
            return;
        }
        self.names(scan, (from, to));
        self.ranges.push((open, to));
    }

    /// The names between the braces of an import, such as `skip as later` or
    /// `skip: later`.
    fn names(&mut self, scan: &Scan<'a>, (from, to): (usize, usize)) {
        for (from, to) in scan.parts(from, to).into_iter().take(MAX_NAMES) {
            let from = from + usize::from(scan.code(from) == "type" && from + 1 < to);
            let (word, name) = (scan.code(from), scan.code(to - 1));
            let (base, words) = match Base::of(word) {
                Some(base) => (base, Vec::new()),
                None if SKIPS.contains(&word) || word == "only" => (Base::Test, vec![(word, from)]),
                None => continue,
            };
            let condition = None;
            self.add(
                name,
                Alias {
                    base,
                    words,
                    condition,
                },
            );
        }
    }

    /// `const { skip: later } = require('node:test')`
    fn require(&mut self, scan: &Scan<'a>, open: usize) {
        let (from, to) = scan.inside(open);
        let call = to + 2 + usize::from(scan.code(to + 2) == "await");
        let is_import = matches!(scan.code(call), "require" | "import");
        if scan.code(to + 1) == "=" && is_import && is_library(scan.text(call + 2)) {
            self.has_library = true;
            self.names(scan, (from, to));
            self.ranges.push((open, to));
        }
    }

    /// `const { skip: later } = it`
    fn parts(&mut self, scan: &Scan<'a>, open: usize) {
        let (from, to) = scan.inside(open);
        let base = Base::of(scan.code(to + 2)).filter(|base| *base != Base::Running);
        let Some(base) = base.filter(|_| scan.code(to + 1) == "=" && scan.code(to + 3) != "(")
        else {
            return;
        };
        for (from, to) in scan.parts(from, to).into_iter().take(MAX_NAMES) {
            let words = vec![(scan.code(from), from)];
            let condition = None;
            self.add(
                scan.code(to - 1),
                Alias {
                    base,
                    words,
                    condition,
                },
            );
        }
        self.ranges.push((open, to + 3));
    }

    /// `const later = it.skip`, `const maybe = here ? it : it.skip`
    fn value(&mut self, scan: &Scan<'a>, at: usize) {
        let from = at + 2;
        if scan.code(at + 1) != "=" {
            return;
        }
        let mut chains = Vec::new();
        let mut i = from;
        while i < from + MAX_VALUE {
            // Another declaration never belongs to a value.
            let is_end = matches!(scan.code(i), ";" | "const" | "let" | "var")
                || i > from && ends_value(scan, i);
            if is_end || i >= scan.tokens.len() {
                break;
            }
            match Base::of(scan.code(i)) {
                Some(base) if base != Base::Running && scan.before(i) != "." => {
                    let (words, end) = chain(scan, i);
                    if scan.code(end) != "(" {
                        chains.push((base, words));
                    } else if words.last().is_some_and(|(word, _)| *word == "extend") {
                        chains.push((base, Vec::new()));
                    }
                    i = end;
                }
                _ => i = scan.skip(i),
            }
        }
        let is_choice = chains.len() > 1;
        let skips = |(_, words): &(Base, Vec<(&str, usize)>)| {
            words.iter().any(|(word, _)| SKIPS.contains(word))
        };
        let best = chains.iter().position(skips).unwrap_or(0);
        if best < chains.len() {
            let (base, words) = chains.swap_remove(best);
            let condition = is_choice.then_some((from, i));
            self.add(
                scan.code(at),
                Alias {
                    base,
                    words,
                    condition,
                },
            );
            self.ranges.push((at, i));
        }
    }
}

pub(super) fn is_library(source: &str) -> bool {
    LIBRARIES.iter().any(|it| source.contains(it))
}

/// Whether a new line starts here that does not go on with the value.
fn ends_value(scan: &Scan, i: usize) -> bool {
    let goes_on = |i: usize| matches!(scan.code(i), "?" | ":" | "." | "&" | "|" | "=" | ">");
    let is_first = scan.tokens.get(i).is_some_and(|token| token.is_first);
    is_first && !goes_on(i) && !goes_on(i - 1)
}

/// The words behind the dots, and where they end.
fn chain<'a>(scan: &Scan<'a>, at: usize) -> (Vec<(&'a str, usize)>, usize) {
    let mut words = Vec::new();
    let mut i = at + 1;
    while scan.code(i) == "." && scan.is_word(i + 1) && words.len() < MAX_VALUE {
        words.push((scan.code(i + 1), i + 1));
        i += 2;
    }
    (words, i)
}
