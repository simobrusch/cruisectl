//! Whether a test of Rust surely runs.

use super::super::leaves::leaves_early;
use super::super::rust_attribute::Attribute;
use super::super::rust_item::Item;
use super::super::scan::Scan;
use super::super::statements::statements;
use super::early::Early;
use super::runs::{MAX_DEPTH, Range, Runs, TOO_DEEP, back};

/// How many tokens can stand between a brace and the word that says what it is for.
const MAX_HEAD: usize = 200;
/// How many tokens can stand between the attributes and `fn`.
const MAX_BEFORE: usize = 12;

/// Attributes that make a test, by their last word.
const TESTS: [&str; 8] = [
    "test",
    "rstest",
    "test_case",
    "test_matrix",
    "quickcheck",
    "gtest",
    "googletest",
    "wasm_bindgen_test",
];
/// Attributes that only say something about a test, or give it other values.
const HARMLESS: [&str; 33] = [
    "allow",
    "awt",
    "case",
    "cold",
    "coverage",
    "deny",
    "deprecated",
    "doc",
    "expect",
    "file_parallel",
    "file_serial",
    "files",
    "forbid",
    "fixture",
    "future",
    "inline",
    "instrument",
    "macro_export",
    "macro_use",
    "must_use",
    "no_mangle",
    "once",
    "parallel",
    "path",
    "serial",
    "should_panic",
    "test_log",
    "timeout",
    "trace",
    "traced_test",
    "track_caller",
    "values",
    "warn",
];
/// Attributes of a whole file or module that leave its tests as they are.
const OF_FILES: [&str; 10] = [
    "allow",
    "deny",
    "doc",
    "expect",
    "feature",
    "forbid",
    "no_std",
    "recursion_limit",
    "type_length_limit",
    "warn",
];
/// Crates whose attributes these are. One of another crate could do anything.
const CRATES: [&str; 26] = [
    "actix_rt",
    "actix_web",
    "async_std",
    "case",
    "clippy",
    "core",
    "futures_test",
    "googletest",
    "ntest",
    "quickcheck_macros",
    "rstest",
    "rstest_reuse",
    "rustfmt",
    "serial_test",
    "smol_potat",
    "sqlx",
    "std",
    "test_case",
    "test_log",
    "test_matrix",
    "tokio",
    "tracing",
    "tracing_test",
    "values",
    "wasm_bindgen_test",
    "future",
];
/// Macros that leave the tests in them as they are.
const MACROS: [&str; 1] = ["proptest"];

const OTHER_ATTRIBUTE: Runs = Runs::Unknown("it has an attribute that isn't known here");
const OTHER_CONDITION: Runs = Runs::Unknown("it has a condition that isn't known here");
const LEFT_OUT: Runs = Runs::Unknown("one of its cases is left out");
const IN_MACRO: Runs = Runs::Unknown("it is in a macro that isn't known here");
const NO_CODE: Runs = Runs::Unknown("its code can't be found");
const IN_OTHER: Runs = Runs::Unknown("it is in code that isn't known here");

pub(super) struct Rust<'a> {
    scan: &'a Scan<'a>,
    early: Early<'a>,
}

/// What the attributes before a function or a module say.
struct Attributes {
    is_test: bool,
    /// `#[should_panic]`
    has_to_panic: bool,
    runs: Runs,
}

impl<'a> Rust<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        Self {
            scan,
            early: Early::new(scan),
        }
    }

    pub(super) fn names(&self) -> Vec<(String, usize)> {
        let scan = self.scan;
        let names = (1..scan.tokens.len()).filter(|&i| scan.is_word(i) && scan.before(i) == "fn");
        names.map(|i| (scan.code(i).to_string(), i)).collect()
    }

    pub(super) fn judge(&self, name: usize) -> Option<(usize, Runs)> {
        let scan = self.scan;
        let start = name - 1;
        let first = self.first(start);
        let own = self.attributes(first);
        let (around, is_in_macro) = self.around(first)?;
        let is_unknown = matches!(own.runs, Runs::Unknown(_));
        if !own.is_test && !is_unknown && !is_in_macro {
            return None;
        }
        let body = Item::at(scan, first).body(scan);
        let early = body
            .is_some_and(|(from, to)| leaves_early(scan, &statements(scan, from, to)).is_some());
        let body = match body {
            _ if early => Runs::Never,
            // Without a panic it fails.
            Some(_) if own.has_to_panic => Runs::Always,
            Some(code) => self.early.whole(code, &|_| false),
            None => NO_CODE,
        };
        Some((start, own.runs.and(around).and(body)))
    }

    /// The first token behind the attributes, such as `pub`.
    fn first(&self, start: usize) -> usize {
        let scan = self.scan;
        let words = ["pub", "async", "const", "unsafe", "extern", "default"];
        let mut first = start;
        for _ in 0..MAX_BEFORE {
            let Some(at) = back(scan, first) else {
                break;
            };
            let is_part = words.contains(&scan.code(at))
                || scan.code(at) == "(" && scan.before(at) == "pub"
                || scan.is_text(at) && scan.before(at) == "extern";
            if !is_part {
                break;
            }
            first = at;
        }
        first
    }

    /// The attributes that end before a token.
    fn attributes(&self, first: usize) -> Attributes {
        let scan = self.scan;
        let mut all = Attributes {
            is_test: false,
            has_to_panic: false,
            runs: Runs::Always,
        };
        let mut end = first;
        while scan.before(end) == "]"
            && let Some(open) = back(scan, end)
            && scan.before(open) == "#"
        {
            self.attribute(scan.inside(open), Runs::Always, &mut all, 0);
            end = open - 1;
        }
        all
    }

    /// Reads one attribute, or those that a `cfg_attr` stands for.
    fn attribute(&self, span: Range, when: Runs, all: &mut Attributes, depth: usize) {
        let scan = self.scan;
        let attribute = Attribute::of(scan, span, None);
        let says = |runs: Runs| match when {
            Runs::Never => Runs::Always,
            // Whatever it says, it says it only sometimes.
            Runs::Sometimes if runs == Runs::Never => Runs::Sometimes,
            Runs::Unknown(_) => when,
            _ => runs,
        };
        let name = attribute.name;
        let args = attribute.args.unwrap_or_default();
        let has_crate = scan.code(span.0 + 1) == ":";
        let is_other = if has_crate {
            !CRATES.contains(&scan.code(span.0))
        } else {
            self.early.sure().is_other(name)
        };
        match name {
            _ if depth > MAX_DEPTH => all.runs = all.runs.and(TOO_DEEP),
            _ if is_other => all.runs = all.runs.and(says(OTHER_ATTRIBUTE)),
            "cfg_attr" => {
                let parts = scan.parts(args.0, args.1);
                let Some((asked, inner)) = parts.split_first() else {
                    all.runs = all.runs.and(OTHER_CONDITION);
                    return;
                };
                let when = when.and(self.condition(*asked, 0));
                for part in inner {
                    self.attribute(*part, when, all, depth + 1);
                }
            }
            "cfg" => all.runs = all.runs.and(says(self.condition(args, 0))),
            "should_panic" if when == Runs::Always => all.has_to_panic = true,
            "ignore" => all.runs = all.runs.and(says(Runs::Never)),
            _ if TESTS.contains(&name) => {
                let mut words = (args.0..args.1).map(|i| scan.code(i));
                // `#[test_case(1 => ignore 2)]`
                if words.any(|word| matches!(word, "ignore" | "inconclusive")) {
                    all.runs = all.runs.and(LEFT_OUT);
                }
                all.is_test = true;
                all.runs = all.runs.and(when);
            }
            _ if HARMLESS.contains(&name) || self.is_of_tool(span) => {}
            _ => all.runs = all.runs.and(says(OTHER_ATTRIBUTE)),
        }
    }

    /// `rustfmt::skip`, `clippy::cognitive_complexity`, `case::visa`
    fn is_of_tool(&self, (from, _): Range) -> bool {
        matches!(self.scan.code(from), "rustfmt" | "clippy" | "case")
    }

    /// The value of a condition in a run of the tests.
    fn condition(&self, (from, to): Range, depth: usize) -> Runs {
        let scan = self.scan;
        // A comma can stand behind the last one.
        let to = to - usize::from(to > from && scan.before(to) == ",");
        let inner = || {
            let (from, to) = scan.inside(from + 1);
            let parts = scan.parts(from, to).into_iter();
            parts.map(|part| self.condition(part, depth + 1))
        };
        let is_call = scan.code(from + 1) == "(" && scan.skip(from + 1) == to;
        match scan.code(from) {
            _ if depth > MAX_DEPTH => TOO_DEEP,
            "all" if is_call => Runs::all(inner()),
            "any" if is_call => inner().fold(Runs::Never, Runs::or),
            "not" if is_call && inner().count() == 1 => Runs::all(inner()).not(),
            "test" | "true" if from + 1 == to => Runs::Always,
            "false" if from + 1 == to => Runs::Never,
            _ if scan.is_word(from) && from + 1 == to => Runs::Sometimes,
            _ if scan.is_word(from) && scan.code(from + 1) == "=" && from + 3 == to => {
                Runs::Sometimes
            }
            _ => OTHER_CONDITION,
        }
    }

    /// Whether the code around a function has it, and whether that is in a macro that
    /// isn't known. There is none in the code of another function.
    fn around(&self, first: usize) -> Option<(Runs, bool)> {
        let scan = self.scan;
        let mut runs = Runs::Always;
        let mut is_in_macro = false;
        let mut at = first;
        for _ in 0..MAX_DEPTH {
            let Some(open) = scan.outer(at) else {
                return Some((runs.and(self.inner(0)), is_in_macro));
            };
            let word = open.checked_sub(2).unwrap_or(open);
            at = open;
            let is_call = scan.before(open) == "!";
            // `macro_rules! cases {`
            if is_call && !MACROS.contains(&scan.code(word)) || !is_call && scan.code(word) == "!" {
                runs = runs.and(IN_MACRO);
                is_in_macro = true;
            } else if is_call {
                // Its tests stay as they are.
            } else if scan.code(open) == "{" && scan.code(word) == "mod" {
                at = self.first(word);
                let of_module = self.attributes(at).runs;
                runs = runs.and(of_module).and(self.inner(open + 1));
            } else if scan.code(open) == "{" && self.is_function(open) {
                return None;
            } else {
                runs = runs.and(IN_OTHER);
            }
        }
        Some((TOO_DEEP, true))
    }

    /// The attributes in some code for all of it: `#![cfg(test)]`.
    fn inner(&self, from: usize) -> Runs {
        let scan = self.scan;
        let mut all = Attributes {
            is_test: false,
            has_to_panic: false,
            runs: Runs::Always,
        };
        let mut i = from;
        while [i, i + 1, i + 2].map(|i| scan.code(i)) == ["#", "!", "["] {
            let span = scan.inside(i + 2);
            let name = Attribute::of(scan, span, None).name;
            if matches!(name, "cfg" | "cfg_attr") {
                self.attribute(span, Runs::Always, &mut all, 0);
            } else if !OF_FILES.contains(&name) {
                // `#![test_runner(cards::run)]`
                all.runs = all.runs.and(OTHER_ATTRIBUTE);
            }
            i = scan.skip(i + 2);
        }
        all.runs
    }

    /// Whether this brace starts the code of a function.
    fn is_function(&self, open: usize) -> bool {
        let scan = self.scan;
        let mut i = open;
        for _ in 0..MAX_HEAD {
            let Some(before) = back(scan, i) else {
                return false;
            };
            match scan.code(before) {
                "fn" => return true,
                ";" | "{" | "}" => return false,
                _ => i = before,
            }
        }
        false
    }

    /// Whether an attribute gives this name to a test: `#[case::visa(1)]`, or
    /// `#[test_case(1; "takes visa")]`.
    pub(super) fn is_in_attribute(&self, name: &str) -> bool {
        let scan = self.scan;
        let has_name = |i: usize| {
            let text = super::said(scan, i).to_lowercase();
            text.replace(|c: char| !c.is_alphanumeric(), "_") == name
        };
        let is_open = |i: usize| scan.code(i) == "[" && scan.before(i) == "#";
        let opens = (0..scan.tokens.len()).filter(|&i| is_open(i));
        let gives = |open: usize| {
            let (from, to) = scan.inside(open);
            let is_known = matches!(scan.code(from), "case" | "test_case" | "values");
            is_known && (from + 1..to).any(has_name)
        };
        opens.into_iter().any(gives)
    }
}
