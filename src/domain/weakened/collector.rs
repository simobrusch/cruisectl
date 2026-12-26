//! Collects what a language finds in one file.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::WeakKind;
use super::body::{Body, Runs};
use super::checks::checks;
use super::extent::extent;
use super::groups::{Range, TOP, groups_at};
use super::helpers::Helpers;
use super::prints::{Prints, top_level};
use super::reading::{About, Mark, OPEN, Reading, Start, Test, name_of};
use super::scan::{Lost, Scan};
use super::whole::Whole;

/// How often each token is read, on average. The code of tests that lie in each
/// other is read once for each of them.
const MAX_READS: usize = 16;
/// Short files may have more.
const MIN_BUDGET: usize = 10_000;

/// The open ranges of a tool: for each rule the marks that wait for their end.
type Waiting = HashMap<String, Vec<usize>>;

pub(super) struct Collector<'a> {
    pub scan: &'a Scan<'a>,
    is_assertion: fn(&Scan, usize) -> bool,
    whole: Whole,
    tokens_left: Option<usize>,
    pub reading: Reading,
    /// Marks whose test is only known at the end: the token, then the mark.
    loose: Vec<(usize, Mark)>,
    /// Code that never runs. Tests in it are none.
    dead: Vec<(usize, usize)>,
    /// The same in tests, for their assertions.
    dead_blocks: Vec<(usize, usize)>,
    open: HashMap<(WeakKind, &'static str), Waiting>,
    /// Where the code of each test starts.
    starts: HashSet<usize>,
    groups: Vec<Range>,
}

impl<'a> Collector<'a> {
    pub(super) fn new(scan: &'a Scan<'a>, is_assertion: fn(&Scan, usize) -> bool) -> Self {
        Self {
            scan,
            is_assertion,
            whole: Whole::new(scan, is_assertion),
            tokens_left: Some((MAX_READS * scan.tokens.len()).max(MIN_BUDGET)),
            reading: Reading::default(),
            loose: Vec::new(),
            dead: Vec::new(),
            dead_blocks: Vec::new(),
            open: HashMap::new(),
            starts: HashSet::new(),
            groups: Vec::new(),
        }
    }

    pub(super) fn mark(&mut self, mark: Mark) {
        self.reading.marks.push(mark);
    }

    /// A mark for everything up to another one, or up to the end.
    pub(super) fn open(&mut self, mark: Mark) {
        let waiting = self.open.entry((mark.kind, mark.tool)).or_default();
        waiting
            .entry(mark.rule.to_string())
            .or_default()
            .push(self.reading.marks.len());
        self.mark(mark);
    }

    /// Ends the open marks for these rules, or for all of them.
    pub(super) fn close(&mut self, of: (WeakKind, &'static str), rules: &[&str], at: usize) {
        let Some(waiting) = self.open.get_mut(&of) else {
            return;
        };
        let ended: Vec<usize> = if rules.is_empty() {
            waiting.drain().flat_map(|(_, marks)| marks).collect()
        } else {
            let marks = rules.iter().filter_map(|rule| waiting.remove(*rule));
            marks.flatten().collect()
        };
        for i in ended {
            let mark = &mut self.reading.marks[i];
            mark.range = mark.range.map(|(from, _)| (from, at));
        }
    }

    /// A mark in the code of a test, or outside of all tests.
    pub(super) fn mark_inside(&mut self, i: usize, mark: Mark) {
        self.loose.push((i, mark));
    }

    /// The code of a group of tests.
    pub(super) fn group(&mut self, name: &str, code: Option<(usize, usize)>) {
        // A name can have all the groups in it, so only its start is read.
        let name = text_number(&name_of(name));
        self.groups
            .extend(code.map(|(from, to)| Range { from, to, name }));
    }

    /// Code that never runs.
    pub(super) fn dead(&mut self, from: usize, to: usize) {
        self.dead.push((from, to));
    }

    /// All of it up to now, in its order.
    pub(super) fn dead_code(&self) -> Vec<(usize, usize)> {
        merged(self.dead.clone())
    }

    /// Whether so many tokens can still be read. If not, the file takes too long.
    pub(super) fn may_read(&mut self, tokens: usize) -> bool {
        self.tokens_left = self.tokens_left.and_then(|left| left.checked_sub(tokens));
        self.has_time()
    }

    /// Whether the check of this file goes on. If not, all that follows is in
    /// vain.
    pub(super) fn has_time(&self) -> bool {
        self.tokens_left.is_some()
    }

    /// `body` is the code that runs, without its brackets.
    pub(super) fn test(
        &mut self,
        name: &str,
        line: u32,
        span: (usize, usize),
        body: Option<(usize, usize)>,
    ) {
        self.reading.tests.push(Test {
            name: name_of(name),
            line,
            span,
            bytes: extent(self.scan, span.0, span.1),
            group: TOP,
            body: None,
            checks: Vec::new(),
            calls: Vec::new(),
            is_sure: true,
        });
        self.starts.extend(body.map(|(from, _)| from));
        let Some((from, to)) = body.filter(|(from, to)| self.may_read(to - from)) else {
            return;
        };
        let whole = &self.whole;
        let (body, Runs { early, dead }) = Body::new(self.scan, whole, (from, to));
        self.dead_blocks.extend(dead);
        if let Some(test) = self.reading.tests.last_mut() {
            let about = About::Test(test.name.clone());
            test.body = Some(body);
            test.calls = whole.calls((from, to));
            self.early(early, about, span.0);
        }
    }

    /// The last test starts before the first of its tokens.
    pub(super) fn last_starts_at(&mut self, first: usize) {
        if let Some(test) = self.reading.tests.last_mut() {
            test.bytes = extent(self.scan, first, test.span.1);
        }
    }

    /// Only something outside of this file can tell whether the last test runs.
    pub(super) fn doubt_last(&mut self) {
        if let Some(test) = self.reading.tests.last_mut() {
            test.is_sure = false;
        }
    }

    /// A return before the end of the code that checks something.
    pub(super) fn early(&mut self, early: Option<(usize, usize)>, about: About, at: usize) {
        if let Some((from, to)) = early {
            let text = self.scan.slice(from, to);
            let mark = Mark::new(WeakKind::TestSkipped, "return", self.scan.line(from), text);
            self.mark(mark.about(about).at(at));
        }
    }

    /// Finds the test around each loose mark. Tests and marks are both walked
    /// through once, with the open tests on a stack.
    pub(super) fn finish(mut self) -> Result<Reading, Lost> {
        if self.tokens_left.is_none() {
            return Err(Lost {
                line: 0,
                why: "it is too large to check, or its code lies in each other too deep",
            });
        }
        self.dead_blocks.extend(&self.dead);
        self.leave_out_dead();
        self.loose.sort_by_key(|(i, _)| *i);
        self.reading.tests.sort_by_key(|test| test.span.0);
        self.find_checks();
        self.find_groups();
        let top_level = if self.loose.is_empty() {
            Vec::new()
        } else {
            top_level(self.scan)
        };
        let mut open: Vec<&Test> = Vec::new();
        let mut later = self.reading.tests.iter().peekable();
        for (i, mark) in self.loose {
            while let Some(test) = later.next_if(|test| test.span.0 <= i) {
                open.push(test);
            }
            while open.last().is_some_and(|test| test.span.1 <= i) {
                open.pop();
            }
            let mark = mark.at(i);
            self.reading.marks.push(match open.last() {
                Some(test) => Mark {
                    group: test.group,
                    ..mark.about(About::Test(test.name.clone()))
                },
                None => {
                    let about = match mark.about {
                        About::File => About::Code(self.scan.place_at(i)),
                        _ => mark.about.clone(),
                    };
                    let around = top_level.partition_point(|(from, _)| *from <= i);
                    let around = around.checked_sub(1).map(|at| Start::Range(top_level[at]));
                    let start = around.or(mark.start);
                    Mark { start, ..mark }.about(about)
                }
            });
        }
        let words = (0..self.scan.tokens.len()).filter(|&i| self.scan.is_word(i));
        self.reading.words = words.map(|i| text_number(self.scan.code(i))).collect();
        self.reading.lines = lines(self.scan);
        find_code(self.scan, &mut self.reading.marks);
        Ok(self.reading)
    }

    /// Gives each assertion that runs to the test around it. The tests have to be
    /// in the order of the file.
    fn find_checks(&mut self) {
        let dead = merged(std::mem::take(&mut self.dead_blocks));
        let mut checks = checks(self.scan, self.is_assertion, &self.starts);
        checks.retain(|check| !is_in(&dead, check.at));
        for test in &mut self.reading.tests {
            let from = checks.partition_point(|check| check.at < test.span.0);
            let to = checks.partition_point(|check| check.at < test.span.1);
            if let Some(body) = &mut test.body {
                body.checks = checks[from..to.max(from)]
                    .iter()
                    .map(|it| it.number)
                    .collect();
                body.checks.sort_unstable();
            }
        }
        let tests = &mut self.reading.tests;
        let mut open: Vec<usize> = Vec::new();
        let mut next = 0;
        for check in checks {
            while tests.get(next).is_some_and(|it| it.span.0 <= check.at) {
                open.push(next);
                next += 1;
            }
            while open.pop_if(|i| tests[*i].span.1 <= check.at).is_some() {}
            match open.last() {
                Some(&i) => tests[i].checks.push(check),
                None => self.reading.checks.push(check),
            }
        }
        self.reading.helpers = Helpers::of(self.scan, &mut self.reading.checks);
    }

    /// The groups around the tests and the marks.
    fn find_groups(&mut self) {
        let tests = self.reading.tests.iter().map(|test| test.span.0);
        let marks = self.reading.marks.iter().map(|mark| mark.at);
        let loose = self.loose.iter().map(|(i, _)| *i);
        let tokens: Vec<usize> = tests.chain(marks).chain(loose).collect();
        let (groups, parents) = groups_at(std::mem::take(&mut self.groups), &tokens);
        let places = self.reading.tests.iter_mut().map(|test| &mut test.group);
        let marks = self.reading.marks.iter_mut();
        let marks = marks.chain(self.loose.iter_mut().map(|(_, mark)| mark));
        for (place, group) in places.chain(marks.map(|mark| &mut mark.group)).zip(groups) {
            *place = group;
        }
        self.reading.groups = parents;
    }

    pub(super) fn leave_out_dead(&mut self) {
        let dead = merged(std::mem::take(&mut self.dead));
        if dead.is_empty() {
            return;
        }
        self.reading.tests.retain(|test| !is_in(&dead, test.span.0));
        self.loose.retain(|(i, _)| !is_in(&dead, *i));
    }

    /// Whether a test starts in this range. The tests have to come in the order
    /// of the file.
    pub(super) fn has_test_in(&self, from: usize, to: usize) -> bool {
        let tests = &self.reading.tests;
        let first = tests.partition_point(|test| test.span.0 < from);
        tests.get(first).is_some_and(|test| test.span.0 < to)
    }
}

/// Finds the code that the marks are for.
fn find_code(scan: &Scan, marks: &mut [Mark]) {
    for mark in marks.iter_mut() {
        if matches!(mark.kind, WeakKind::LintOff | WeakKind::CoverageOut) {
            mark.start = mark.range.map(Start::Range).or(mark.start);
        }
    }
    if marks.iter().all(|mark| mark.start.is_none()) {
        return;
    }
    let prints = Prints::new(scan);
    for mark in marks {
        mark.code = mark.start.and_then(|start| prints.code(scan, start));
    }
}

/// Ranges in their order, with those that touch made one.
pub(super) fn merged(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut all: Vec<(usize, usize)> = Vec::new();
    for (from, to) in ranges {
        match all.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => all.push((from, to)),
        }
    }
    all
}

/// Whether a token lies in one of these ranges, which [`merged`] gave.
pub(super) fn is_in(ranges: &[(usize, usize)], i: usize) -> bool {
    end_of(ranges, i).is_some()
}

/// The end of the range in which a token lies.
pub(super) fn end_of(ranges: &[(usize, usize)], i: usize) -> Option<usize> {
    let after = ranges.partition_point(|(from, _)| *from <= i);
    let (_, end) = ranges.get(after.checked_sub(1)?)?;
    (i < *end).then_some(*end)
}

/// A number for each line that has a word in it.
fn lines(scan: &Scan) -> Vec<(usize, u64)> {
    let mut found = Vec::new();
    let mut last = 0;
    for i in 0..scan.tokens.len() {
        let line = scan.tokens[i].line;
        if line != last {
            last = line;
            let place = scan.place_at(i);
            if place.words.contains(|c: char| c.is_alphanumeric()) {
                found.push((i, text_number(&place.words)));
            }
        }
    }
    found
}

/// It is never saved, so another version of Rust may give another one.
pub(super) fn text_number(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The range of a mark for a whole file.
pub(super) const WHOLE: (usize, usize) = (0, OPEN);

/// Where each word stands for the first and for the last time.
pub(super) fn first_and_last<'a>(scan: &Scan<'a>) -> HashMap<&'a str, (usize, usize)> {
    let mut uses: HashMap<&str, (usize, usize)> = HashMap::new();
    for i in (0..scan.tokens.len()).filter(|&i| scan.is_word(i)) {
        uses.entry(scan.code(i)).or_insert((i, i)).1 = i;
    }
    uses
}
