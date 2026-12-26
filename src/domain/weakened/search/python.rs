//! Whether a test of Python surely runs.

use std::collections::HashSet;

use super::super::leaves::leaves_early;
use super::super::python_lines::{Line, colon, lines};
use super::super::python_skip::{Names, names};
use super::super::reading::{Reading, file_name};
use super::super::scan::Scan;
use super::super::statements::statements;
use super::early::Early;
use super::python_marks::{ALIAS, Marks};
use super::runs::{MAX_DEPTH, MAX_SKIPS, Range, Runs, TOO_DEEP, TOO_MANY, on_level};

const NO_COLON: Runs = Runs::Unknown("the first line of its function can't be read");
const LEFT_OUT: Runs = Runs::Unknown("it is in a class that a runner may leave out");
const OTHER_MEANING: Runs = Runs::Unknown("its name gets another meaning later in the file");
const OF_UNITTEST: Runs = Runs::Unknown("only classes of `unittest` run in a file with this name");
const IMPORTED: Runs = Runs::Unknown("it comes from somewhere else");
const IN_OTHER: Runs = Runs::Unknown("it is in a block that isn't known here");
const IN_FUNCTION: Runs = Runs::Unknown("a function in it has a skip");
const PART_OF_MORE: Runs = Runs::Unknown("its skip is a part of a longer line");
const YIELDS: Runs = Runs::Unknown("its function has a `yield`, so it may not run");
const NOT_AWAITED: Runs = Runs::Unknown("its class may not wait for it, so it may not run");
const OTHER_RUN: Runs = Runs::Unknown("the file changes how its tests are run");
const ENDS: Runs = Runs::Unknown("the file may end before it");
const GIVEN_AWAY: Runs = Runs::Unknown("its skip is given to something else");

/// Methods of a class that decide how `unittest` runs its tests.
const RUNS: [&str; 4] = ["__call__", "__getattribute__", "debug", "run"];

pub(super) struct Python<'a> {
    scan: &'a Scan<'a>,
    reading: &'a Reading,
    lines: Vec<Line>,
    /// The line around each line that starts its block.
    around: Vec<Option<usize>>,
    /// Other names for the functions that skip.
    skips: Names<'a>,
    /// The names of Pytest itself, as in `import pytest as p`.
    pytests: HashSet<&'a str>,
    early: Early<'a>,
    /// Whether Pytest reads this file by itself. If not, only `unittest` does.
    is_of_pytest: bool,
    /// The lines of the classes that say themselves how a test is run.
    runners: HashSet<usize>,
    /// What the file says about all of its tests.
    file: Runs,
}

/// Whether a runner looks into a file: Pytest reads `test_*.py` and `*_test.py`, and
/// `unittest` reads `test*.py`.
pub(super) fn is_place(path: &str) -> bool {
    let name = file_name(path);
    name.starts_with("test") || is_of_pytest(path)
}

fn is_of_pytest(path: &str) -> bool {
    let name = file_name(path);
    name.starts_with("test_") || name.ends_with("_test.py")
}

impl<'a> Python<'a> {
    pub(super) fn new(scan: &'a Scan<'a>, reading: &'a Reading, path: &str) -> Self {
        let lines = lines(scan);
        let mut open: Vec<usize> = Vec::new();
        let around = lines.iter().enumerate().map(|(at, line)| {
            while open.pop_if(|it| lines[*it].indent >= line.indent).is_some() {}
            let around = open.last().copied();
            open.push(at);
            around
        });
        let is_other = |i: &usize| {
            let words = [0, 1, 2].map(|next| scan.code(i + next));
            words == ["import", "pytest", "as"]
        };
        let others = (0..scan.tokens.len()).filter(is_other);
        let pytests = others.map(|i| scan.code(i + 3)).chain(["pytest"]);
        let mut python = Self {
            pytests: pytests.collect(),
            around: around.collect(),
            scan,
            reading,
            lines,
            skips: names(scan),
            runners: HashSet::new(),
            file: Runs::Always,
            early: Early::new(scan),
            is_of_pytest: is_of_pytest(path) || !is_place(path),
        };
        python.file = python.whole(None);
        for line in 0..python.lines.len() {
            let from = python.lines[line].from;
            let def = from + usize::from(scan.code(from) == "async");
            if scan.code(def) != "def" {
                continue;
            }
            let name = scan.code(def + 1);
            match python.scope(line) {
                Some(class) if RUNS.contains(&name) => {
                    python.runners.insert(class);
                }
                None if name == "load_tests" || name.starts_with("pytest_") => {
                    python.file = python.file.and(OTHER_RUN);
                }
                _ => {}
            }
        }
        python
    }

    /// Functions by their names, and names from other files.
    pub(super) fn names(&self) -> Vec<(String, usize)> {
        let scan = self.scan;
        let is_name = |i: &usize| {
            let is_new = || scan.before(*i) == "def" || self.is_bound(*i);
            scan.code(*i).starts_with("test") && is_new()
        };
        let names = (0..scan.tokens.len()).filter(is_name);
        names.map(|i| (scan.code(i).to_string(), i)).collect()
    }

    fn line_of(&self, i: usize) -> usize {
        let after = self.lines.partition_point(|line| line.from <= i);
        after.saturating_sub(1)
    }

    fn first(&self, line: usize) -> &'a str {
        let from = self.lines[line].from;
        let from = from + usize::from(self.scan.code(from) == "async");
        self.scan.code(from)
    }

    /// The lines around a line, from the inner to the outer ones.
    fn above(&self, line: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(self.around[line], |&line| self.around[line])
    }

    /// The class or function around a line.
    fn scope(&self, line: usize) -> Option<usize> {
        let mut above = self.above(line).take(MAX_DEPTH);
        above.find(|&line| matches!(self.first(line), "def" | "class"))
    }

    /// Whether a name gets a value here that nobody can see, in an import or a loop.
    fn is_bound(&self, i: usize) -> bool {
        let scan = self.scan;
        if !scan.is_word(i) || scan.before(i) == "." {
            return false;
        }
        let is_import = matches!(self.first(self.line_of(i)), "import" | "from");
        let is_set = scan.code(i + 1) == "=" && scan.code(i + 2) != "=" && scan.is_first(i);
        let is_plain = |i: usize| {
            let word = scan.code(i);
            let is_number = word.starts_with(|c: char| c.is_ascii_digit());
            scan.is_text(i) || is_number || matches!(word, "None" | "True" | "False" | "[" | "{")
        };
        is_import && scan.code(i + 1) != "as" && scan.code(i + 1) != "import"
            || matches!(scan.before(i), "class" | "for" | "as")
            || [1, 2].map(|next| scan.code(i + next)) == [":", "="]
            || is_set && !is_plain(i + 2)
    }

    pub(super) fn judge(&self, name: usize) -> Option<(usize, Runs)> {
        let scan = self.scan;
        let line = self.line_of(name);
        let scope = self.scope(line);
        if scope.is_some_and(|scope| self.first(scope) == "def") {
            return None;
        }
        if scan.before(name) != "def" {
            // A test of this name before or after it is looked at by itself.
            let is_other = |i: usize| scan.before(i) == "def" && scan.code(i) == scan.code(name);
            let has_test = (1..scan.tokens.len()).any(is_other);
            let is_kind = scan.before(name) != "class";
            return (!has_test && is_kind).then_some((name, IMPORTED));
        }
        let Line { from, to, .. } = self.lines[line];
        let start = name - 1;
        let decorators = self.decorators(line);
        let is_fixture = |(from, to): &Range| (*from..*to).any(|i| scan.code(i) == "fixture");
        if decorators.iter().any(is_fixture) {
            return None;
        }
        let head = colon(scan, start, to);
        if head >= to || from > start {
            return Some((start, NO_COLON));
        }
        let end = self.end(line);
        let code = self.code((head + 1, end), line);
        let own = || {
            self.decorated(&decorators)
                .and(self.classes(line, start))
                .and(self.blocks(line, None).registered())
                .and(self.meaning(name, end))
        };
        Some((start, code.and(own()).and(self.file)))
    }

    /// What its decorators leave of a function or a class.
    fn decorated(&self, decorators: &[Range]) -> Runs {
        if decorators.len() > MAX_SKIPS {
            return TOO_MANY;
        }
        let marks = self.marks();
        Runs::all(decorators.iter().map(|it| marks.runs(*it, 0)))
    }

    fn marks(&self) -> Marks<'a, '_> {
        Marks {
            scan: self.scan,
            skips: &self.skips,
        }
    }

    /// The first token behind the block of a line.
    fn end(&self, line: usize) -> usize {
        let indent = self.lines[line].indent;
        let mut rest = self.lines[line + 1..].iter();
        let next = rest.find(|it| {
            self.scan.count(1);
            it.indent <= indent
        });
        next.map_or(self.scan.tokens.len(), |line| line.from)
    }

    /// The lines with `@` above a function or a class, without that sign.
    fn decorators(&self, line: usize) -> Vec<Range> {
        let before = self.lines[..line].iter().rev();
        let is_one = |it: &&Line| self.scan.code(it.from) == "@";
        let lines = before.take_while(is_one);
        let lines = lines.take(MAX_SKIPS + 1);
        lines.map(|line| (line.from + 1, line.to)).collect()
    }

    /// Whether a runner takes the tests of all classes around a line.
    fn classes(&self, line: usize, start: usize) -> Runs {
        let test = self.reading.tests.iter().find(|test| {
            self.scan.count(1);
            test.span.0 == start
        });
        if !test.is_some_and(|test| test.is_sure) && self.scope(line).is_some() {
            return LEFT_OUT;
        }
        let classes = self.above(line).take(MAX_DEPTH);
        let classes: Vec<usize> = classes
            .filter(|line| self.first(*line) == "class")
            .collect();
        if !self.is_of_pytest && !classes.iter().any(|class| self.is_of_unittest(*class)) {
            return OF_UNITTEST;
        }
        // Neither runner looks for classes in a class of `unittest`.
        let is_based = |class: &usize| has_base(self.scan, self.lines[*class].from);
        if classes.len() > 1 && classes.iter().any(is_based) {
            return LEFT_OUT;
        }
        if classes.iter().any(|class| self.runners.contains(class)) {
            return OTHER_RUN;
        }
        Runs::all(classes.into_iter().map(|class| {
            self.decorated(&self.decorators(class))
                .and(self.whole(Some(class)))
                .and(self.meaning(self.lines[class].from + 1, self.end(class)))
        }))
    }

    /// `class PayTest(unittest.TestCase):`
    fn is_of_unittest(&self, class: usize) -> bool {
        let Line { from, to, .. } = self.lines[class];
        let head = from..colon(self.scan, from, to);
        head.skip(2)
            .any(|i| self.scan.code(i).ends_with("TestCase"))
    }

    /// What the lines of a class or a file say about all tests in it: `pytestmark`,
    /// `__test__`, and a skip outside of functions.
    fn whole(&self, class: Option<usize>) -> Runs {
        let scan = self.scan;
        let lines = match class {
            Some(class) => {
                let end = self.end(class);
                class + 1..self.lines.partition_point(|line| line.from < end)
            }
            None => 0..self.lines.len(),
        };
        let mut runs = Runs::Always;
        let mut count = 0;
        for at in lines {
            let Line { from, to, .. } = self.lines[at];
            let is_set = matches!(scan.code(from), "pytestmark" | "__test__");
            let is_skip = |i: &usize| self.is_skip(*i) || class.is_none() && self.is_end(*i);
            let skip = if is_set {
                None
            } else {
                (from..to).find(is_skip)
            };
            if !is_set && skip.is_none() || self.scope(at) != class {
                continue;
            }
            count += 1;
            if count > MAX_SKIPS {
                return runs.and(TOO_MANY);
            }
            let own = match skip {
                Some(skip) => self.skip(skip, at),
                None => self.marks().setting((from, to)),
            };
            let is_exit = skip.is_some_and(|i| scan.code(i) != "raise" && self.is_end(i));
            let own = match self.blocks(at, class) {
                Runs::Never => Runs::Always,
                Runs::Sometimes if own == Runs::Never => Runs::Sometimes,
                Runs::Unknown(why) if own != Runs::Always => Runs::Unknown(why),
                _ => own,
            };
            // `if not docker(): sys.exit(0)` can end the run without a failure.
            runs = runs.and(if is_exit && own == Runs::Sometimes {
                ENDS
            } else {
                own
            });
        }
        runs
    }

    /// Whether the blocks around a line run, up to the one that starts with `until`.
    fn blocks(&self, line: usize, until: Option<usize>) -> Runs {
        let mut runs = Runs::Always;
        for (depth, block) in self.above(line).enumerate() {
            if Some(block) == until {
                break;
            }
            if depth > MAX_DEPTH {
                return TOO_DEEP;
            }
            runs = runs.and(match self.first(block) {
                "class" | "try" | "finally" => Runs::Always,
                "with" if until.is_some() => Runs::Always,
                "def" => IN_FUNCTION,
                "except" => Runs::Sometimes,
                "if" => self.asked(block),
                "elif" => self.asked(block).and(self.others(block)),
                "else" => self.others(block),
                _ => IN_OTHER,
            });
        }
        runs
    }

    /// The condition of an `if`.
    fn asked(&self, line: usize) -> Runs {
        let Line { from, to, .. } = self.lines[line];
        self.marks()
            .condition((from + 1, colon(self.scan, from, to)))
    }

    /// Whether none of the conditions before an `else` was true.
    fn others(&self, line: usize) -> Runs {
        let mut runs = Runs::Always;
        let indent = self.lines[line].indent;
        let before = (0..line).rev().filter(|&it| {
            self.scan.count(1);
            self.lines[it].indent <= indent
        });
        for (count, other) in before.enumerate() {
            if count == MAX_DEPTH {
                return runs.and(TOO_MANY);
            }
            runs = runs.and(match self.first(other) {
                "if" => return runs.and(self.asked(other).not()),
                "elif" => self.asked(other).not(),
                // The `else` of a `try`.
                "except" => return Runs::Sometimes,
                _ => return IN_OTHER,
            });
        }
        runs
    }

    /// Whether a name still stands for the test at the end of the file.
    fn meaning(&self, name: usize, end: usize) -> Runs {
        let scan = self.scan;
        let scope = self.scope(self.line_of(name));
        let is_other = |i: usize| {
            let is_new = || {
                self.is_bound(i)
                    || scan.is_first(i) && scan.code(i + 1) != "("
                    || scan.before(i) == "del"
                    || scan.before(i) == "(" && i > 1 && scan.code(i - 2) == "setattr"
                    || scan.before(i) == "def" && self.is_fixture(i)
            };
            scan.code(i) == scan.code(name) && is_new() && self.scope(self.line_of(i)) == scope
        };
        if (end..scan.tokens.len()).any(is_other) {
            OTHER_MEANING
        } else {
            Runs::Always
        }
    }

    fn is_fixture(&self, name: usize) -> bool {
        let decorators = self.decorators(self.line_of(name));
        let mut tokens = decorators.into_iter().flat_map(|(from, to)| from..to);
        tokens.any(|i| self.scan.code(i) == "fixture")
    }

    /// Whether a test goes on to its end: it could skip itself or return too early.
    fn code(&self, (from, to): Range, line: usize) -> Runs {
        let scan = self.scan;
        if leaves_early(scan, &statements(scan, from, to)).is_some() {
            return Runs::Never;
        }
        let is_yield =
            |i: usize| scan.code(i) == "yield" && self.scope(self.line_of(i)) == Some(line);
        if (from..to).any(is_yield) {
            return YIELDS;
        }
        let scope = self.scope(line).map(|scope| self.lines[scope].from);
        let is_case = scope.is_some_and(|class| self.early.sure().is_case(class));
        // Without an `await`, a call only gives back a coroutine.
        let is_async = scan.code(self.lines[line].from) == "async";
        if is_async && scope.is_some_and(|class| has_base(scan, class)) {
            return NOT_AWAITED;
        }
        let mut runs = self
            .early
            .whole((from, to), &|name| name == "self" && is_case);
        for (count, i) in (from..to).filter(|&i| self.is_skip(i)).enumerate() {
            if count == MAX_SKIPS {
                return runs.and(TOO_MANY);
            }
            let at = self.line_of(i);
            let own = self.skip(i, at);
            let around = if at == line {
                Runs::Always
            } else {
                self.blocks(at, Some(line))
            };
            runs = runs.and(own.not().and(around).not());
        }
        runs
    }

    /// Whether a word is a skip of the test around it, and not `reader.skip(...)`.
    fn is_skip(&self, i: usize) -> bool {
        let scan = self.scan;
        let word = self.skips.get(scan.code(i)).copied();
        let word = word.unwrap_or(scan.code(i));
        let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
        let is_alone = scan.before(i) != ".";
        match word {
            // It also has a meaning without a call, as in `raises(SkipTest)`.
            "SkipTest" => {
                let start = if is_alone { i } else { i.saturating_sub(2) };
                scan.before(start) == "raise"
            }
            "skipTest" => !is_alone && matches!(owner, "self" | "cls"),
            "skip" | "xfail" if is_alone => {
                scan.code(i + 1) == "(" && !matches!(scan.before(i), "def" | "import" | "as" | "@")
            }
            "skip" | "xfail" | "exit" => !is_alone && self.pytests.contains(owner),
            _ => false,
        }
    }

    /// Whether a line of the file itself ends all of it: `sys.exit()`.
    fn is_end(&self, i: usize) -> bool {
        let scan = self.scan;
        let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
        match scan.code(i) {
            "raise" => true,
            "exit" | "_exit" | "quit" => {
                scan.code(i + 1) == "(" && (scan.before(i) != "." || matches!(owner, "os" | "sys"))
            }
            _ => false,
        }
    }

    /// What a skip leaves of the test, by what stands before it on its line.
    fn skip(&self, i: usize, line: usize) -> Runs {
        let scan = self.scan;
        let start = if scan.before(i) == "." { i - 2 } else { i };
        let is_raised = scan.before(start) == "raise";
        let start = start - usize::from(is_raised);
        if scan.code(i + 1) != "(" && !is_raised && scan.code(i) != "raise" {
            return GIVEN_AWAY;
        }
        let Line { from, to, .. } = self.lines[line];
        let head = colon(scan, from, to);
        let is_in_head = || on_level(scan, (from, to)).any(|i| i == start);
        if start == from {
            return Runs::Never;
        }
        // `if old: pytest.skip()`
        if head < start && matches!(scan.before(start), ":" | ";") && is_in_head() {
            return match self.first(line) {
                "if" => self.asked(line).not(),
                "elif" => self.asked(line).and(self.others(line)).not(),
                "else" => self.others(line).not(),
                "except" => Runs::Sometimes,
                "try" | "finally" | "with" | "def" => Runs::Never,
                _ => IN_OTHER,
            };
        }
        if scan.before(start) == ";" && head >= to {
            return Runs::Never;
        }
        PART_OF_MORE
    }

    /// Whether an own decorator may give this name to a test: `parameterized` makes
    /// `test_pays_0_visa` of `test_pays`.
    pub(super) fn is_made(&self, name: &str) -> bool {
        let scan = self.scan;
        let is_start = |i: usize| {
            let start = scan.code(i);
            let rest = name.strip_prefix(start);
            scan.before(i) == "def"
                && start.starts_with("test")
                && rest.is_some_and(|rest| rest.starts_with('_'))
        };
        let marks = self.marks();
        let is_unknown = |i: usize| {
            let decorators = self.decorators(self.line_of(i));
            let mut own = decorators.into_iter().map(|it| marks.runs(it, 0));
            own.any(|runs| runs == ALIAS)
        };
        let starts = (1..scan.tokens.len()).filter(|i| is_start(*i));
        let mut starts = starts.enumerate();
        starts.any(|(count, i)| count == super::MAX_LOOKED_AT || is_unknown(i))
    }
}

/// `class PayTest(Base):`, by its first token
fn has_base(scan: &Scan, class: usize) -> bool {
    scan.partner(class + 2) > Some(class + 3)
}
