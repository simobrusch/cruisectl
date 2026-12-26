//! Looks for tests by their names in the files of one commit.
//!
//! Nothing is compared here, and nobody is asked. In doubt, a name is unsure: a
//! proof that is missing costs a look, a false one costs trust.
//!
//! # What this doesn't see
//!
//! - Tests of Rust that only an attribute of a macro makes, such as `#[apply(...)]`,
//!   or a macro that puts their names together. The same for all names that code of
//!   another file makes.
//! - Tests of Python that a class has from a base class: they are found in the file
//!   of the base class.
//! - A skip that is neither in the test nor for its groups or its file: in a helper, in
//!   `beforeEach`, in a `TestMain` of another file, or because another test has an
//!   `.only`. The runs show it.
//! - Tests in files that don't look like tests and are in a language without rules
//!   here.

use std::collections::HashSet;

use super::collector::{is_in, merged};
use super::other_tests::OtherTests;
use super::reading::{About, Effect, Mark, Place, Reading, Test, name_of};
use super::said::said;
use super::scan::{Scan, Tongue, without_quotes};
use super::sides::{LANGUAGES, MAX_BYTES, language_of};
use super::{Rules, Text, WeakKind};

/// How many tests of one name are looked at. Nobody can tell two apart, so more of
/// them say nothing new.
const MAX_SAME: usize = 2;

/// What a file says about the names that somebody asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Named<'n> {
    /// In the order of the file, and at most two for each name.
    pub found: Vec<NamedTest<'n>>,
    /// The file may have a test with this name, or one more, and nobody can tell.
    pub unsure: Vec<&'n str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NamedTest<'n> {
    pub name: &'n str,
    pub line: u32,
    /// Whether it never runs unless somebody asks for it, or can't fail as others do.
    pub is_skipped: bool,
}

/// Whether a file with this path can have tests, as far as its name says.
pub(crate) fn can_have_tests(path: &str) -> bool {
    match language_of(path).map(|at| LANGUAGES[at]) {
        // Go only looks into files with one ending.
        Some(language) if language.tongue() == Tongue::Go => {
            language.place(path) == Place::TestName
        }
        Some(_) => true,
        None => OtherTests.applies(path),
    }
}

/// The tests that have one of these names. The name of a test is its own one,
/// without its groups. `is_meant` says that somebody claims to have seen a test in
/// this file.
///
/// A large file takes a moment, so call it where nothing else waits.
pub(crate) fn tests_named<'n>(
    path: &str,
    text: &Text,
    names: &[&'n str],
    is_meant: bool,
) -> Named<'n> {
    let unsure = |names| Named {
        found: Vec::new(),
        unsure: names,
    };
    let language = language_of(path).map(|at| LANGUAGES[at]);
    let is_place = is_meant
        || match language {
            Some(language) => language.place(path) != Place::Elsewhere,
            None => can_have_tests(path),
        };
    let Text::Whole(source) = text else {
        return unsure(if is_place { names.to_vec() } else { Vec::new() });
    };
    let names = names.iter().copied();
    let names: Vec<&str> = names.filter(|name| may_have(source, name)).collect();
    if names.is_empty() {
        return Named::default();
    }
    let Some(language) = language.filter(|_| source.len() <= MAX_BYTES) else {
        return unsure(if is_place { names } else { Vec::new() });
    };
    let scan = Scan::new(source, language.tongue());
    let read = scan.and_then(|scan| {
        let reading = language.read(&scan, path)?;
        Ok(Search::new(&scan, &reading).run(&names))
    });
    read.unwrap_or_else(|_| unsure(names))
}

/// Whether all words of a name are somewhere in a text. Without that, no test in it
/// has this name, in whatever language it is.
fn may_have(source: &str, name: &str) -> bool {
    let has_numbers = || ["\\u", "\\x", "\\U"].iter().any(|it| source.contains(it));
    let is_there = |word: &str| source.contains(word) || !word.is_ascii() && has_numbers();
    words(name).all(is_there)
}

/// The words of a name. Numbers are none: they often come from a table or a count.
fn words(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.contains(|c: char| !c.is_ascii_digit()))
}

struct Search<'a> {
    scan: &'a Scan<'a>,
    reading: &'a Reading,
    /// The tests whose names stand in the code.
    tests: Vec<Known<'a>>,
}

struct Known<'a> {
    test: &'a Test,
    name: String,
    /// The token of its name, if that is a text.
    title: Option<usize>,
}

impl Known<'_> {
    /// A run of Go writes `_` for each space in the name of a part.
    fn has_name(&self, name: &str, tongue: Tongue) -> bool {
        let is_part = tongue == Tongue::Go && self.title.is_some();
        self.name == name || is_part && self.name.replace(char::is_whitespace, "_") == name
    }
}

impl<'a> Search<'a> {
    fn new(scan: &'a Scan<'a>, reading: &'a Reading) -> Self {
        let known = |test: &'a Test| {
            let title = title(scan, test);
            let name = match (title, scan.tongue()) {
                (Some(title), _) => said(scan.text(title), scan.tongue()),
                (None, Tongue::Script) => return None,
                (None, _) => test.name.to_string(),
            };
            Some(Known { test, name, title })
        };
        Self {
            scan,
            reading,
            tests: reading.tests.iter().filter_map(known).collect(),
        }
    }

    fn run<'n>(&self, names: &[&'n str]) -> Named<'n> {
        let mut found = Vec::new();
        for name in names {
            let tongue = self.scan.tongue();
            let same = self.tests.iter().filter(|it| it.has_name(name, tongue));
            found.extend(same.take(MAX_SAME).map(|it| (it.test, *name)));
        }
        found.sort_by_key(|(test, _)| test.span.0);
        let found = found.into_iter().map(|(test, name)| NamedTest {
            name,
            line: test.line,
            is_skipped: self.is_skipped(test),
        });
        Named {
            found: found.collect(),
            unsure: self.made(names),
        }
    }

    /// Whether the test, a group or a test around it is marked as one that never runs.
    fn is_skipped(&self, test: &Test) -> bool {
        let start = test.span.0;
        let tests = self.reading.tests.iter();
        let around: Vec<&Test> = tests.filter(|it| has(it.span, start)).collect();
        let is_of = |mark: &Mark, it: &Test| {
            let is_name = matches!(&mark.about, About::Test(name) if *name == it.name);
            // What a test does before it returns has run.
            let is_reached = it.span.0 == start || mark.tool != "return";
            is_name && mark.group == it.group && has(it.span, mark.at) && is_reached
        };
        let is_for = |mark: &Mark| match (mark.range, &mark.about) {
            (Some(range), _) => has(range, start),
            (None, About::File) => true,
            (None, _) => {
                around.iter().any(|it| is_of(mark, it)) && !is_behind_if(self.scan, mark.at)
            }
        };
        let mut marks = self.reading.marks.iter().filter(|mark| skips(mark));
        marks.any(is_for)
    }

    /// The names that tests may get while they run.
    fn made<'n>(&self, names: &[&'n str]) -> Vec<&'n str> {
        if self.reading.made.is_empty() {
            return Vec::new();
        }
        let scan = self.scan;
        let all = 0..scan.tokens.len();
        if scan.tongue() == Tongue::Rust {
            // A name for a macro stands there as it is.
            let made = merged(self.reading.made.clone());
            let is_name = |i: &usize| scan.is_word(*i) && scan.before(*i) != "fn";
            let given: HashSet<&str> = all
                .filter(|i| is_name(i) && is_in(&made, *i))
                .map(|i| scan.code(i))
                .collect();
            let names = names.iter().copied();
            return names.filter(|name| given.contains(name)).collect();
        }
        // Others put it together from texts, but not from the names of other tests.
        let starts: HashSet<usize> = self.reading.made.iter().map(|made| made.0).collect();
        let is_plain = |it: &&Known| !starts.contains(&it.test.span.0);
        let titles = self.tests.iter().filter_map(|it| it.title);
        let titles: HashSet<usize> = titles.collect();
        let filled = self.tests.iter().filter(|it| !is_plain(it));
        let filled: Vec<&str> = filled.map(|it| it.name.as_str()).collect();
        let texts = all.filter(|i| scan.is_text(*i) && !titles.contains(i));
        let texts: Vec<String> = texts.map(|i| said(scan.text(i), scan.tongue())).collect();
        let may_be = |name: &&str| {
            let filled = filled.iter().copied().filter(|title| title != name);
            let texts: Vec<&str> = texts.iter().map(String::as_str).chain(filled).collect();
            words(name).all(|word| texts.iter().any(|text| text.contains(word)))
        };
        names.iter().copied().filter(may_be).collect()
    }
}

/// Whether a token is in a range. One without a body has only its first token.
fn has((from, to): (usize, usize), i: usize) -> bool {
    from == i || (from..to).contains(&i)
}

/// Whether a mark says that its tests never run, or pass whatever they find.
fn skips(mark: &Mark) -> bool {
    mark.kind == WeakKind::TestSkipped
        && mark.effect == Effect::Weakens
        // `testing.Short()` is a condition itself.
        && mark.tool != "Short"
        && !mark.is_conditional()
}

/// Whether a skip is in a condition without braces, as in `if (old) t.skip()`.
fn is_behind_if(scan: &Scan, at: usize) -> bool {
    let mut start = at;
    while scan.before(start) == "." && start > 1 {
        start -= 2;
    }
    match scan.before(start) {
        "else" | "&" | "|" | "?" => true,
        // Python: `if old: pytest.skip()`, but not in the line after `def test():`.
        ":" => !scan.is_first(start),
        ")" => {
            let open = scan.partner(start - 1);
            open.is_some_and(|open| matches!(scan.before(open), "if" | "for" | "while"))
        }
        _ => false,
    }
}

/// The token of a name that is one text, as in `it('pays', ...)`.
fn title(scan: &Scan, test: &Test) -> Option<usize> {
    let start = test.span.0;
    if scan.is_text(start) {
        return Some(start);
    }
    let is_first = |i: &usize| {
        let open = scan.outer(*i).filter(|open| open + 1 == *i);
        open.is_some_and(|open| scan.code(open) == "(" && scan.outer(open) == scan.outer(start))
    };
    let is_name = |i: &usize| name_of(without_quotes(scan.text(*i))) == test.name;
    let may_have = scan.tongue() == Tongue::Script;
    let mut tokens = (start..test.span.1).filter(|_| may_have);
    tokens.find(|i| scan.is_text(*i) && is_first(i) && is_name(i))
}
