//! What a language's rules see in one file.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use super::WeakKind;
use super::body::Body;
use super::checks::Check;
use super::digest::Digest;
use super::doc_tests::Example;
use super::groups::{Group, Parents, TOP};
use super::helpers::Helpers;
use super::modules::Module;
use super::scan::{Lost, Scan, Tongue, start_of};

/// How many bytes of a name are kept, and of a marker for its ID. Never change it: accepted
/// changes would come back.
const MAX_NAME: usize = 1000;
/// How many bytes of a marker are shown. There can be very many of them inside each other,
/// so this can't be as much as of a test.
const MAX_SHOWN: usize = 4000;
/// How many bytes of a rule or a condition are kept as they are.
const MAX_RULE: usize = 100;
/// How many rules one marker can name one by one.
const MAX_RULES: usize = 50;

/// A language, or a family of them.
pub(super) trait Language: Sync {
    fn tongue(&self) -> Tongue;
    /// Whether this language reads the file. The path has `/` between folders.
    fn reads(&self, path: &str) -> bool;
    /// Whether a test runner looks into a file with this path.
    fn place(&self, path: &str) -> Place;
    fn read(&self, scan: &Scan, path: &str) -> Result<Reading, Lost>;
}

/// How sure it is that a test runner looks into a file, judged by its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Place {
    Elsewhere,
    /// It is in a folder for tests.
    TestFolder,
    /// It has a name that runners look for.
    TestName,
}

#[derive(Debug)]
pub(super) struct Test {
    pub name: Rc<str>,
    pub line: u32,
    /// The tokens of the whole test.
    pub span: (usize, usize),
    /// The bytes of it, with its attributes or annotations.
    pub bytes: (usize, usize),
    pub group: Group,
    pub body: Option<Body>,
    /// Its assertions in their order, without those of its parts.
    pub checks: Vec<Check>,
    /// The functions that it calls and that sound like a check.
    pub calls: Vec<u32>,
    /// Whether a runner takes it for sure. A class of Python may only have a
    /// base class that makes its methods tests.
    pub is_sure: bool,
}

/// Some code. It is known by its words, so a new format is no change.
#[derive(Clone, Debug)]
pub(super) struct Excerpt {
    pub words: Rc<str>,
    /// The same as it is written.
    pub shown: Rc<str>,
}

impl PartialEq for Excerpt {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words
    }
}

impl Eq for Excerpt {}

impl Hash for Excerpt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.words.hash(state);
    }
}

impl From<String> for Excerpt {
    fn from(text: String) -> Self {
        let words: Rc<str> = text.into();
        Self {
            shown: Rc::clone(&words),
            words,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum About {
    Test(Rc<str>),
    Code(Excerpt),
    /// The whole file, or everything from there on.
    File,
}

/// A place in the code that changes what is checked.
#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub kind: WeakKind,
    pub effect: Effect,
    /// What reads the marker, or what it is, such as `eslint` or `skip`.
    pub tool: &'static str,
    /// Which rule or condition, or `*` for all.
    pub rule: Rc<str>,
    pub about: About,
    /// The token at which it stands.
    pub at: usize,
    /// The group around it, or around its test.
    pub group: Group,
    /// The tokens that it reaches, if those are more than the code it stands at.
    pub range: Option<(usize, usize)>,
    /// How many lines it covers, if it says so.
    pub size: usize,
    pub line: u32,
    /// The start of the marker as it is written. IDs are made of it.
    pub text: Rc<str>,
    /// More of it to show, if there is more.
    pub longer: Option<Rc<str>>,
    /// Where the code starts that it is for, if that can move with it.
    pub start: Option<Start>,
    /// The code itself, which the collector finds.
    pub code: Option<Code>,
    /// The table of a whole package that has no cases in this file.
    pub table: Option<Rc<str>>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Start {
    /// A function, a type or a statement.
    Item(usize),
    /// A line, with the block that starts on it.
    Line(usize),
    Range((usize, usize)),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Code {
    pub range: (usize, usize),
    /// Equal code has an equal one.
    pub print: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Effect {
    /// It weakens a check: a new one is a finding.
    Weakens,
    /// The same, but only for a test that was there before. A new test may
    /// expect a panic.
    WeakensOldTests,
    /// It may weaken a check: a new one is a note.
    Unsure,
    /// It is a check itself: a lost one is a finding.
    Guards,
}

#[derive(Debug, Default)]
pub(super) struct Reading {
    pub tests: Vec<Test>,
    pub marks: Vec<Mark>,
    /// The lines of Rust that name other files.
    pub modules: Vec<Module>,
    /// The first token of each line of code and a number for the line.
    pub lines: Vec<(usize, u64)>,
    /// A number for each word.
    pub words: HashSet<u64>,
    pub groups: Parents,
    pub examples: Vec<Example>,
    /// The assertions outside of tests.
    pub checks: Vec<Check>,
    pub helpers: Helpers,
    /// Go: the tables of the package that have cases.
    pub full: HashSet<Rc<str>>,
}

/// The end of the range of a marker that nothing ends.
pub(super) const OPEN: usize = usize::MAX;

pub(super) const ALL_RULES: &str = "*";

impl Mark {
    pub(super) fn new(kind: WeakKind, tool: &'static str, line: u32, text: &str) -> Self {
        Self {
            kind,
            effect: Effect::Weakens,
            tool,
            rule: ALL_RULES.into(),
            about: About::File,
            at: 0,
            group: TOP,
            range: None,
            size: 1,
            line,
            text: start_of(text, MAX_NAME).into(),
            longer: longer(text),
            start: None,
            code: None,
            table: None,
        }
    }

    /// All that can be shown of it.
    pub(super) fn shown(&self) -> &str {
        self.longer.as_ref().unwrap_or(&self.text)
    }

    pub(super) fn with_rule(self, rule: &str) -> Self {
        let rule = short_rule(rule);
        Self { rule, ..self }
    }

    pub(super) fn about(self, about: About) -> Self {
        Self { about, ..self }
    }

    pub(super) fn at(self, at: usize) -> Self {
        Self { at, ..self }
    }

    pub(super) fn with_range(self, range: Option<(usize, usize)>) -> Self {
        Self { range, ..self }
    }

    pub(super) fn starting(self, start: Start) -> Self {
        let start = Some(start);
        Self { start, ..self }
    }

    pub(super) fn with_size(self, size: usize) -> Self {
        Self { size, ..self }
    }

    pub(super) fn with_effect(self, effect: Effect) -> Self {
        Self { effect, ..self }
    }

    /// Whether the test runs at least sometimes. A condition such as `if true`
    /// is none.
    pub(super) fn is_conditional(&self) -> bool {
        const FIXED: [&str; 16] = [
            "true", "false", "True", "False", "if", "else", "any", "all", "not", "None", "for",
            "while", "in", "_", "range", "null",
        ];
        let is_fixed =
            |word: &str| FIXED.contains(&word) || word.chars().all(|c| c.is_ascii_digit());
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut words = self.rule.split(|c| !is_word(c)).filter(|it| !it.is_empty());
        self.kind == WeakKind::TestSkipped && words.any(|word| !is_fixed(word))
    }

    /// One mark for each rule of a list, or one for all rules.
    pub(super) fn for_each(self, rules: &[&str]) -> Vec<Self> {
        if rules.is_empty() {
            return vec![self];
        }
        let (named, rest) = rules.split_at(rules.len().min(MAX_RULES));
        let rest = (!rest.is_empty()).then(|| rest.join(","));
        named
            .iter()
            .copied()
            .chain(rest.as_deref())
            .map(|rule| self.clone().with_rule(rule))
            .collect()
    }
}

/// What a long marker says. If it is cut here too, it ends with a sign for that, because
/// otherwise it would pass for all of the change.
fn longer(text: &str) -> Option<Rc<str>> {
    let is_cut = text.len() > MAX_SHOWN;
    let sign = if is_cut { "…" } else { "" };
    (text.len() > MAX_NAME).then(|| format!("{}{sign}", start_of(text, MAX_SHOWN)).into())
}

/// A long rule is cut, and gets a print of the whole one.
pub(super) fn short_rule(rule: &str) -> Rc<str> {
    if rule.len() <= MAX_RULE {
        return rule.into();
    }
    let print = Digest::default().with(rule.as_bytes()).hex();
    format!("{}… {print}", start_of(rule, MAX_RULE)).into()
}

/// Cuts a very long name, but keeps names of different length apart.
pub(super) fn name_of(text: &str) -> Rc<str> {
    if text.len() <= MAX_NAME {
        return text.into();
    }
    format!("{}… ({} bytes)", start_of(text, MAX_NAME), text.len()).into()
}

/// The parts of a path.
pub(super) fn folders(path: &str) -> impl Iterator<Item = &str> {
    path.rsplit('/').skip(1)
}

/// What follows the last dot. Upper and lower case differ: no tool takes
/// `pay.RS` for a file of Rust.
pub(super) fn extension(path: &str) -> &str {
    file_name(path).rsplit_once('.').map_or("", |(_, end)| end)
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
