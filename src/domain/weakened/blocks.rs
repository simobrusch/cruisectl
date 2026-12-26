//! The classes and functions of a Python file, and what keeps its tests from
//! running.

use std::collections::{HashMap, HashSet};

use super::WeakKind;
use super::bases::{Inherits, inherits};
use super::collector::Collector;
use super::python_lines::{Line, assigned, colon};
use super::python_skip::{Names, names, skip};
use super::reading::{ALL_RULES, About, Effect, Mark, Reading};
use super::scan::{Lost, Scan};
use super::statements::never_runs;

struct Block<'a> {
    indent: usize,
    what: What<'a>,
}

enum What<'a> {
    Class(Class<'a>),
    /// `if` and `else`, with the line.
    Condition(String),
    Function(Function<'a>),
}

struct Class<'a> {
    name: &'a str,
    at: usize,
    trust: Trust,
    /// Marks for all its tests.
    marks: Vec<Mark>,
    /// What its base classes have.
    inherits: Inherits,
}

/// How sure it is that a runner looks into a class.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Trust {
    /// Its name or a base class may be known to the runner.
    Maybe,
    /// Pytest does, because of the name `Test...`, unless there is an
    /// `__init__`.
    ByName,
    /// It is one of `unittest`.
    ByBase,
}

struct Function<'a> {
    name: &'a str,
    at: usize,
    /// Where its code starts.
    body: usize,
    is_test: bool,
}

struct FoundTest<'a> {
    function: Function<'a>,
    end: usize,
    is_sure: bool,
    /// The token of its class, or 0.
    class: usize,
}

/// Walks through the lines and knows which blocks are open.
pub(super) struct Blocks<'a> {
    scan: &'a Scan<'a>,
    found: Collector<'a>,
    /// What is imported under another name.
    other_names: Names<'a>,
    open: Vec<Block<'a>>,
    /// The marks of the decorators that wait for their function.
    waiting: Vec<Mark>,
    is_fixture: bool,
    /// These only count in a file with tests: a token if the test around it is
    /// still to be found, and the mark.
    skips: Vec<(Option<usize>, Mark)>,
    tests: Vec<FoundTest<'a>>,
    /// Where the tests with a name are in `tests`, each with its class.
    names: HashMap<(usize, &'a str), Vec<usize>>,
    /// The names in use, also of tests that are not finished.
    seen: HashSet<(usize, &'a str)>,
    classes: HashMap<&'a str, (usize, Trust)>,
    /// What each class of this file gives to those that are made from it.
    gives: HashMap<&'a str, Inherits>,
    /// Classes that pytest leaves out after all.
    left_out: HashSet<usize>,
}

fn is_init(name: &str) -> bool {
    matches!(name, "__init__" | "__new__")
}

impl<'a> Blocks<'a> {
    pub(super) fn new(scan: &'a Scan<'a>, found: Collector<'a>) -> Self {
        Self {
            scan,
            found,
            other_names: names(scan),
            open: Vec::new(),
            waiting: Vec::new(),
            is_fixture: false,
            skips: Vec::new(),
            tests: Vec::new(),
            names: HashMap::new(),
            seen: HashSet::new(),
            classes: HashMap::new(),
            gives: HashMap::new(),
            left_out: HashSet::new(),
        }
    }

    pub(super) fn line(&mut self, line: &Line) {
        self.close(line.indent, line.from);
        let scan = self.scan;
        if scan.code(line.from) == "@" {
            self.is_fixture |= (line.from..line.to).any(|i| scan.code(i) == "fixture");
            let marks = (line.from..line.to).filter_map(|i| skip(scan, i, &self.other_names));
            self.waiting.extend(marks);
            return;
        }
        for i in line.from..line.to {
            if let Some(mark) = skip(scan, i, &self.other_names) {
                self.skip_in_code(i, mark);
            }
        }
        let start = line.from + usize::from(scan.code(line.from) == "async");
        match scan.code(start) {
            "def" => self.function(start, line),
            "class" => self.class(start, line),
            "if" | "elif" | "else" | "except" => self.condition_at(line),
            "for" | "while" if never_runs(scan, line.from, line.to) => self.condition_at(line),
            "del" => {
                let names: Vec<_> = (start + 1..line.to).map(|i| scan.code(i)).collect();
                self.forget(&names);
            }
            _ => {
                let names = assigned(scan, line);
                if names.iter().any(|name| is_init(name)) {
                    self.look_for_pytest();
                }
                self.forget(&names);
            }
        }
        self.waiting.clear();
        self.is_fixture = false;
    }

    fn condition_at(&mut self, line: &Line) {
        let end = line.to.min(line.from + 100);
        self.open.push(Block {
            indent: line.indent,
            what: What::Condition(self.scan.plain(line.from, end)),
        });
    }

    /// These names stand for something else from here on.
    fn forget(&mut self, names: &[&'a str]) {
        if self.is_in_function() {
            return;
        }
        let class = self.class_around().map_or(0, |class| class.at);
        for &name in names {
            for test in self.names.remove(&(class, name)).unwrap_or_default() {
                self.tests[test].function.is_test = false;
            }
            self.seen.remove(&(class, name));
            self.gives.remove(name);
            if let Some((at, _)) = self.classes.remove(name) {
                self.left_out.insert(at);
            }
        }
    }

    /// Closes the blocks that end before a line with this indent.
    fn close(&mut self, indent: usize, end: usize) {
        while let Some(block) = self.open.pop_if(|block| block.indent >= indent) {
            match block.what {
                What::Function(function) if function.is_test => {
                    let class = self.class_around().map_or(0, |class| class.at);
                    let is_sure = self.classes_around().all(|it| it.trust > Trust::Maybe);
                    let names = self.names.entry((class, function.name)).or_default();
                    names.push(self.tests.len());
                    self.tests.push(FoundTest {
                        function,
                        end,
                        is_sure,
                        class,
                    });
                }
                What::Class(class) => {
                    let range = Some((class.at + 1, end));
                    self.found.group(class.name, range);
                    let last = self.tests.last().map_or(0, |test| test.function.at);
                    let has = if last > class.at {
                        Inherits::Tests
                    } else {
                        class.inherits
                    };
                    self.gives.insert(class.name, has);
                    let marks = class.marks.into_iter();
                    let marks = marks.filter_map(|mark| match has {
                        _ if mark.tool != "__test__" => Some(mark),
                        // It only says that a helper is no test.
                        Inherits::Nothing => None,
                        Inherits::Unknown => Some(mark.with_effect(Effect::Unsure)),
                        Inherits::Tests => Some(mark),
                    });
                    self.skips
                        .extend(marks.map(|mark| (None, mark.at(class.at).with_range(range))));
                }
                _ => {}
            }
        }
    }

    fn classes_around(&self) -> impl Iterator<Item = &Class<'a>> {
        self.open
            .iter()
            .rev()
            .filter_map(|block| match &block.what {
                What::Class(class) => Some(class),
                _ => None,
            })
    }

    fn class_around(&self) -> Option<&Class<'a>> {
        self.classes_around().next()
    }

    fn is_in_function(&self) -> bool {
        let is_function = |block: &Block| matches!(block.what, What::Function(_));
        self.open.iter().any(is_function)
    }

    fn condition(&self) -> Option<&str> {
        self.open.iter().rev().find_map(|block| match &block.what {
            What::Condition(text) => Some(text.as_str()),
            _ => None,
        })
    }

    fn skip_in_code(&mut self, i: usize, mark: Mark) {
        let mark = match self.condition() {
            Some(condition) if &*mark.rule == ALL_RULES => mark.with_rule(condition),
            _ => mark,
        };
        if self.is_in_function() {
            self.skips.push((Some(i), mark));
            return;
        }
        let class = self
            .open
            .iter_mut()
            .rev()
            .find_map(|it| match &mut it.what {
                What::Class(class) => Some(class),
                _ => None,
            });
        match class {
            Some(class) => {
                let about = About::Code(format!("class {}", class.name).into());
                class.marks.push(mark.about(about));
            }
            None => self.skips.push((None, mark.about(About::File))),
        }
    }

    fn function(&mut self, at: usize, line: &Line) {
        let scan = self.scan;
        let name = scan.code(at + 1);
        let is_test = name.starts_with("test") && !self.is_in_function() && !self.is_fixture;
        let about = About::Test(name.into());
        let waiting = self.waiting.drain(..);
        self.skips
            .extend(waiting.map(|mark| (None, mark.about(about.clone()).at(at))));
        if let Some(condition) = self.condition().filter(|_| is_test) {
            let line = scan.line(at);
            let mark = Mark::new(WeakKind::TestSkipped, "if", line, condition);
            let mark = mark.with_rule(condition).about(about).at(at);
            self.skips.push((None, mark));
        }
        if is_test {
            self.look_for_another(name, at);
        }
        if is_init(name) {
            self.look_for_pytest();
        }
        self.open.push(Block {
            indent: line.indent,
            what: What::Function(Function {
                name,
                at,
                body: colon(scan, at, line.to) + 1,
                is_test,
            }),
        });
    }

    /// Pytest leaves out a class with an `__init__`, but `unittest` does not.
    fn look_for_pytest(&mut self) {
        if let Some(Block {
            what: What::Class(class),
            ..
        }) = self.open.last()
            && class.trust != Trust::ByBase
        {
            self.left_out.insert(class.at);
        }
    }

    /// Python forgets the first of two functions with the same name.
    fn look_for_another(&mut self, name: &'a str, at: usize) {
        let class = self.class_around().map_or(0, |class| class.at);
        let is_new = self.seen.insert((class, name));
        if !is_new && self.condition().is_none() {
            let text = self.scan.slice(at, at + 2);
            let mark = Mark::new(WeakKind::TestGone, "twice", self.scan.line(at), text);
            self.skips
                .push((None, mark.about(About::Test(name.into())).at(at)));
        }
    }

    fn class(&mut self, at: usize, line: &Line) {
        let scan = self.scan;
        let name = scan.code(at + 1);
        let about = About::Code(format!("class {name}").into());
        let waiting = self.waiting.drain(..);
        let marks = waiting.map(|mark| mark.about(about.clone())).collect();
        let trust = self.trust(name, at + 2);
        let inherits = inherits(self.scan, at + 2, &self.gives);
        self.classes.insert(name, (at, trust));
        self.open.push(Block {
            indent: line.indent,
            what: What::Class(Class {
                name,
                at,
                trust,
                marks,
                inherits,
            }),
        });
    }

    fn trust(&self, name: &str, open: usize) -> Trust {
        let scan = self.scan;
        let (from, to) = if scan.code(open) == "(" {
            scan.inside(open)
        } else {
            (open, open)
        };
        let of_unittest = |i: usize| {
            let base = scan.code(i);
            let is_own = matches!(self.classes.get(base), Some((_, Trust::ByBase)));
            is_own || base.contains("TestCase")
        };
        if (from..to).any(of_unittest) {
            Trust::ByBase
        } else if name.starts_with("Test") {
            Trust::ByName
        } else {
            Trust::Maybe
        }
    }

    pub(super) fn finish(mut self, is_place: bool) -> Result<Reading, Lost> {
        self.close(0, self.scan.tokens.len());
        let mut found = self.found;
        for test in self.tests {
            let Function {
                name,
                at,
                body,
                is_test,
            } = test.function;
            if is_test && !self.left_out.contains(&test.class) {
                let line = self.scan.line(at);
                // A head at the end of the file can lack its colon and all of its code.
                let body = (body.min(test.end), test.end);
                found.test(name, line, (at, test.end), Some(body));
                if !test.is_sure {
                    found.doubt_last();
                }
            }
        }
        if is_place || !found.reading.tests.is_empty() {
            for (i, mark) in self.skips {
                match i {
                    Some(i) => found.mark_inside(i, mark),
                    None => found.mark(mark),
                }
            }
        }
        found.finish()
    }
}
