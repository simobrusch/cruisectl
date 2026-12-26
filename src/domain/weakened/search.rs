//! Looks for tests by their names in the files of one commit.
//!
//! Nothing is compared here, and nobody is asked. A test counts as running only if its
//! code has a form that a known runner surely runs, or runs under a condition. A name is
//! not there only if nothing in the file can make a test of it. All the rest is unsure,
//! with a reason: a proof that is missing costs a look, a false one costs trust.
//!
//! # What this doesn't see
//!
//! - Names that are glued together, such as `'vi' + 'sa'`, or that a macro or code of
//!   another file puts together.
//! - Tests that a function of another file makes, if it isn't given a name and a
//!   function as the usual ones are. The same for `` test`takes visa` ``.
//! - Tests of Python that a class has from a base class: they are found in the file
//!   of the base class.
//! - What [`early`] doesn't see of tests that pass without their checks.
//! - A skip that is neither in the test nor for its groups or its file: in a helper, in
//!   `beforeEach`, or in a `TestMain` of another file. The runs show it.
//! - What other files say about this one: `#[cfg(any())] mod pay;`, a file of Rust that
//!   no `mod` names, a base class or `conftest.py` that runs the tests in its own way, or
//!   settings of the runner that leave it out. The runs show it too.
//! - Whether a condition of a skip or of the build is ever true, and whether a table has
//!   rows. A test that is only there under another condition is unsure.
//! - Tests in files that don't look like tests and are in a language without rules
//!   here.

mod budget;
mod early;
mod functions;
mod go;
mod go_build;
mod inner;
mod java;
mod known;
mod loops;
mod made;
mod place;
mod python;
mod python_marks;
mod runs;
mod rust;
mod script;
mod script_names;
mod sure;
mod unclear;

use std::collections::{HashMap, HashSet};

pub(crate) use budget::Budget;
use go::Go;
use java::Java;
use made::Made;
use python::Python;
use runs::Runs;
use rust::Rust;
use script::Script;

use super::collector::{is_in, merged};
use super::names::{is_folder_of_tests, is_of_tests};
use super::other_tests::OtherTests;
use super::reading::{Place, Reading, extension, file_name, folders};
use super::said;
use super::scan::{BYTES, Scan, Tongue};
use super::sides::{LANGUAGES, MAX_BYTES, language_of};
use super::work;
use super::{Rules, Text};

/// How many tests of one name are looked at. Nobody can tell two apart, so more of
/// them say nothing new.
const MAX_SAME: usize = 2;
/// How many places with one name are looked at.
const MAX_LOOKED_AT: usize = 64;

const TOO_LARGE: &str = "it is too large to read";

/// What a file says about the names that somebody asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Named<'n> {
    /// In the order of the file, and at most two for each name.
    pub found: Vec<NamedTest<'n>>,
    /// The file may have a test with this name, or one more, and nobody can tell.
    pub unsure: Vec<Unsure<'n>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unsure<'n> {
    pub name: &'n str,
    pub why: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NamedTest<'n> {
    pub name: &'n str,
    pub line: u32,
    /// Whether it never runs unless somebody asks for it, or can't fail as others do.
    /// If a condition decides, it isn't skipped here, and the runs show it. One that may
    /// return too early isn't named here at all: no run shows that, so it is unsure.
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
        None => OtherTests.applies(path) || is_named_like_tests(path),
    }
}

/// Endings of files that say `test` in their names and have none: results, settings
/// and what a test compares with.
const DATA: [&str; 44] = [
    "avif", "bin", "bmp", "class", "conf", "css", "csv", "db", "diff", "gif", "golden", "gz",
    "html", "ico", "ini", "jar", "jpeg", "jpg", "json", "jsonl", "less", "lock", "log", "map",
    "md", "out", "patch", "pdf", "png", "pyc", "rst", "scss", "snap", "sql", "sqlite", "svg",
    "toml", "tsv", "txt", "webp", "xml", "yaml", "yml", "zip",
];

/// Whether a file of an unknown language has the name of a test, as `pay_test.zig`.
fn is_named_like_tests(path: &str) -> bool {
    let ending = extension(path);
    let is_of_folder =
        || matches!(ending, "robot" | "coffee") && folders(path).any(is_folder_of_tests);
    !DATA.contains(&ending) && (is_of_tests(file_name(path)) || is_of_folder())
}

/// The tests that have one of these names. The name of a test is its own one,
/// without its groups. `is_meant` says that somebody claims to have seen a test in
/// this file.
///
/// It takes its work from the budget, and what is left once that is spent is unsure. A
/// large file takes a moment, so call it where nothing else waits.
pub(crate) fn tests_named<'n>(
    path: &str,
    text: &Text,
    names: &[&'n str],
    is_meant: bool,
    budget: &mut Budget,
) -> Named<'n> {
    let unsure = |names: Vec<&'n str>, why| Named {
        found: Vec::new(),
        unsure: names.into_iter().map(|name| Unsure { name, why }).collect(),
    };
    let language = language_of(path).map(|at| LANGUAGES[at]);
    let is_known_place = match language {
        Some(language) if language.tongue() == Tongue::Python => python::is_place(path),
        Some(language) => language.place(path) != Place::Elsewhere,
        None => can_have_tests(path),
    };
    let is_place = is_meant || is_known_place;
    let source = match text {
        Text::Whole(source) => source,
        // A picture or a database only has a name like a test.
        Text::NotText(_) if !is_meant && language.is_none() && !OtherTests.applies(path) => {
            return Named::default();
        }
        _ if is_place => return unsure(names.to_vec(), "nobody could read the file"),
        _ => return Named::default(),
    };
    let mut limit = budget.next();
    let Some(cost) = cost(source, names).filter(|cost| *cost < limit) else {
        return unsure(names.to_vec(), TOO_LARGE);
    };
    work::add(cost - source.len());
    budget.take(cost);
    limit -= cost;
    let words = Words::of(source);
    let all = names;
    let names = names.iter().copied();
    let names: Vec<&str> = names.filter(|name| words.may_have(name)).collect();
    // The words of a made name can all stand in another file.
    let makes_names = language.is_some_and(|it| {
        let tongue = it.tongue();
        matches!(tongue, Tongue::Script | Tongue::Go | Tongue::Java)
    });
    if names.is_empty() && !makes_names {
        return Named::default();
    }
    let Some(language) = language.filter(|_| source.len() <= MAX_BYTES) else {
        let why = if language.is_some() {
            "the file is too large"
        } else {
            "its language isn't known here"
        };
        return if is_place {
            unsure(names, why)
        } else {
            Named::default()
        };
    };
    if language.tongue() == Tongue::Go && !is_known_place {
        // Go never looks into another file.
        return Named::default();
    }
    let asked = if makes_names { all } else { &names };
    let too_large = || {
        unsure(
            if is_place {
                asked.to_vec()
            } else {
                names.clone()
            },
            TOO_LARGE,
        )
    };
    let read = Scan::new(source, language.tongue()).and_then(|scan| {
        let read = scan.within(limit, || {
            let reading = language.read(&scan, path)?;
            match scan.unbalanced {
                Some(lost) => Err(lost),
                None => Ok(Search::new(&scan, &reading, path, is_known_place).run(asked)),
            }
        });
        budget.take(scan.steps());
        read.unwrap_or_else(|| Ok(too_large()))
    });
    read.unwrap_or_else(|lost| unsure(names, lost.why))
}

/// How many steps it takes to look for the words of these names in a text, and to split
/// it into words and signs.
fn cost(source: &str, names: &[&str]) -> Option<usize> {
    let looks = names.iter().map(|name| words(name).count()).sum::<usize>();
    let looks = looks.checked_mul(source.len() / BYTES + 1)?;
    looks.checked_add(source.len())
}

/// The words of a file, to see which names it can't have.
struct Words {
    /// In small letters.
    text: String,
    /// The same with the letters that are written as numbers.
    said: Option<String>,
}

impl Words {
    fn of(source: &str) -> Self {
        let said = source.contains('\\').then(|| said::unescaped(source));
        Self {
            text: source.to_lowercase(),
            said: said.map(|text| text.to_lowercase()),
        }
    }

    /// Whether all words of a name are somewhere in the text. Without that, no test in
    /// it has this name, in whatever language it is.
    fn may_have(&self, name: &str) -> bool {
        let said = self.said.as_deref().unwrap_or_default();
        words(&name.to_lowercase()).all(|word| self.text.contains(word) || said.contains(word))
    }
}

/// The words of a name. Numbers are none: they often come from a table or a count.
fn words(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.contains(|c: char| !c.is_ascii_digit()))
}

/// What a language finds in a file, without asking whether a runner looks into it.
enum Finder<'a> {
    Rust(Rust<'a>),
    Script(Script<'a>),
    Python(Python<'a>),
    Go(Go<'a>),
    Java(Java<'a>),
}

struct Search<'a> {
    scan: &'a Scan<'a>,
    reading: &'a Reading,
    finder: Finder<'a>,
    /// Where the names stand that a test may have.
    names: HashMap<String, Vec<usize>>,
    made: Made,
    /// Whether a runner looks into this file by itself.
    is_place: bool,
}

impl<'a> Search<'a> {
    fn new(scan: &'a Scan<'a>, reading: &'a Reading, path: &str, is_place: bool) -> Self {
        let finder = match scan.tongue() {
            Tongue::Rust => Finder::Rust(Rust::new(scan)),
            Tongue::Script => Finder::Script(Script::new(scan)),
            Tongue::Python => Finder::Python(Python::new(scan, reading, path)),
            Tongue::Go => Finder::Go(Go::new(scan, reading)),
            Tongue::Java => Finder::Java(Java::new(scan)),
        };
        let (all, made) = match &finder {
            Finder::Rust(it) => (it.names(), Vec::new()),
            Finder::Script(it) => (it.names(), it.made()),
            Finder::Python(it) => (it.names(), Vec::new()),
            Finder::Go(it) => (it.names(), it.made()),
            Finder::Java(it) => (it.names(), it.made()),
        };
        // A name that stands there says nothing about the others.
        let is_title = |i: &usize| match &finder {
            Finder::Script(it) => it.is_title(*i),
            Finder::Go(_) => scan.is_text(*i),
            _ => false,
        };
        let titles = all.iter().map(|(_, i)| *i).filter(is_title);
        let titles: HashSet<usize> = titles.chain(made.iter().map(|title| title.0)).collect();
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (name, i) in all {
            // A run of Go writes `_` for each space in the name of a part.
            let other = name.replace(char::is_whitespace, "_");
            if scan.tongue() == Tongue::Go && other != name {
                names.entry(other).or_default().push(i);
            }
            names.entry(name).or_default().push(i);
        }
        Self {
            made: Made::new(scan, &made, &titles),
            scan,
            reading,
            finder,
            names,
            is_place,
        }
    }

    fn run<'n>(&self, names: &[&'n str]) -> Named<'n> {
        let mut found = Vec::new();
        let mut unsure = Vec::new();
        for &name in names {
            let mut doubt = self.doubt(name);
            let mut same = 0;
            let places = self.names.get(name).into_iter().flatten();
            for (count, &place) in places.enumerate() {
                if count == MAX_LOOKED_AT {
                    doubt = doubt.or(Some("too many places in it have this name"));
                }
                if same == MAX_SAME || count == MAX_LOOKED_AT {
                    break;
                }
                let Some((at, runs)) = self.judge(place) else {
                    continue;
                };
                if let Runs::Unknown(why) = runs {
                    doubt = doubt.or(Some(why));
                    continue;
                }
                same += 1;
                let line = self.scan.line(at);
                let is_skipped = runs == Runs::Never;
                found.push((
                    at,
                    NamedTest {
                        name,
                        line,
                        is_skipped,
                    },
                ));
            }
            unsure.extend(doubt.map(|why| Unsure { name, why }));
        }
        found.sort_by_key(|(at, _)| *at);
        Named {
            found: found.into_iter().map(|(_, test)| test).collect(),
            unsure,
        }
    }

    fn judge(&self, place: usize) -> Option<(usize, Runs)> {
        let (at, runs) = match &self.finder {
            Finder::Rust(it) => it.judge(place),
            Finder::Script(it) => it.judge(place),
            Finder::Python(it) => it.judge(place),
            Finder::Go(it) => it.judge(place),
            Finder::Java(it) => it.judge(place),
        }?;
        let is_place = if self.is_place {
            Runs::Always
        } else {
            Runs::Unknown("runners don't look into this file by themselves")
        };
        Some((at, runs.and(is_place)))
    }

    /// Why the file may have a test of this name besides those whose names stand there.
    fn doubt(&self, name: &str) -> Option<&'static str> {
        let is_made = self.made.may_have(self.scan, name)
            || match &self.finder {
                Finder::Rust(it) => it.is_in_attribute(name) || self.is_in_macro(name),
                Finder::Python(it) => it.is_made(name),
                _ => false,
            };
        is_made.then_some("the file makes names of tests while it runs")
    }

    /// Whether a macro of Rust is given this name, outside of functions.
    fn is_in_macro(&self, name: &str) -> bool {
        let scan = self.scan;
        let made = merged(self.reading.made.clone());
        let is_name = |i: usize| scan.code(i) == name && scan.before(i) != "fn" && is_in(&made, i);
        !made.is_empty() && (0..scan.tokens.len()).any(is_name)
    }
}

/// What a text in the code says.
fn said(scan: &Scan, i: usize) -> String {
    said::said(scan.text(i), scan.tongue())
}
