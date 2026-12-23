//! Markers that move together with their code. The same code with the same
//! marker is checked as much as before, wherever it is.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use super::WeakKind;
use super::code::Compared;
use super::collector::{is_in, merged};
use super::count::{Placed, rule_of};
use super::groups::Group;
use super::moved::Found;
use super::reading::{About, Code, Effect, Mark, OPEN};
use super::sides::Sides;
use super::work;

/// How often each test and each line is looked at, on average.
const MAX_READS: usize = 32;

/// What a marker does, whatever it is about.
type Does<'a> = (WeakKind, &'a str, &'a str, Effect);
/// The same with the code that it is for.
type Same<'a> = (Does<'a>, u64);
/// A test: its file, group and name.
type Name<'a> = (usize, Group, &'a str);
/// How often each line was in a file before, and is now.
type Lines = HashMap<u64, (usize, usize)>;

fn does(mark: &Mark) -> Does<'_> {
    (mark.kind, mark.tool, rule_of(mark), mark.effect)
}

pub(super) struct Along<'a> {
    compared: &'a Compared<'a>,
    /// How many markers came to a file, or left it, with their code.
    came: HashMap<(usize, Same<'a>), usize>,
    left: HashMap<(usize, Same<'a>), usize>,
    /// What applied to the tests before: by their name, with the places of the
    /// markers, or by their place.
    old_names: HashMap<(Name<'a>, Does<'a>), Vec<usize>>,
    /// The names that several tests of a group had.
    shared_names: HashSet<Name<'a>>,
    old_ranges: HashMap<(usize, Does<'a>), Vec<(usize, usize)>>,
    /// The new tests, in the order of their files and places.
    tests: Vec<usize>,
    /// Files whose tests all come from one other. If one of them runs alone, the
    /// rest was left out before as well.
    of_one_source: HashSet<usize>,
    steps_left: Cell<usize>,
}

impl<'a> Along<'a> {
    pub(super) fn new(compared: &'a Compared<'a>, old: &[Placed<'a>], new: &[Placed<'a>]) -> Self {
        let mut old_names: HashMap<_, Vec<_>> = HashMap::new();
        let mut old_ranges: HashMap<_, Vec<_>> = HashMap::new();
        for Placed { file, mark, .. } in old {
            match (&mark.about, mark.range) {
                (_, Some(range)) => {
                    old_ranges
                        .entry((*file, does(mark)))
                        .or_default()
                        .push(range);
                }
                (About::File, None) => {
                    let all = old_ranges.entry((*file, does(mark))).or_default();
                    all.push((0, OPEN));
                }
                (About::Test(name), None) => {
                    let key = ((*file, mark.group, &**name), does(mark));
                    old_names.entry(key).or_default().push(mark.at);
                }
                (About::Code(_), None) => {}
            }
        }
        for places in old_names.values_mut() {
            places.sort_unstable();
        }
        let mut names = HashSet::new();
        let shared_names = compared.old.iter().map(name_of);
        let shared_names = shared_names.filter(|name| !names.insert(*name)).collect();
        let old_ranges = old_ranges.into_iter();
        let mut tests: Vec<usize> = (0..compared.new.len()).collect();
        tests.sort_by_key(|&i| place(compared, i));
        let lines = compared.sides.iter().map(|it| it.was.reading.lines.len());
        let steps = MAX_READS * (tests.len() + new.len() + lines.sum::<usize>());
        let mut along = Self {
            compared,
            came: HashMap::new(),
            left: HashMap::new(),
            old_names,
            shared_names,
            old_ranges: old_ranges.map(|(key, all)| (key, merged(all))).collect(),
            tests,
            of_one_source: of_one_source(compared),
            steps_left: Cell::new(steps),
        };
        along.match_code(old, new);
        along
    }

    /// Whether this new marker came with its code from another place.
    pub(super) fn came(&mut self, it: &Placed<'a>) -> bool {
        let is_known = it.mark.code.is_some_and(|code| {
            let key = (it.file, (does(it.mark), code.print));
            take(&mut self.came, &key)
        });
        is_known || self.has_same_tests(it)
    }

    /// Whether this lost marker went to another file with its code.
    pub(super) fn left(&mut self, it: &Placed<'a>) -> bool {
        it.mark.code.is_some_and(|code| {
            let key = (it.file, (does(it.mark), code.print));
            take(&mut self.left, &key)
        })
    }

    /// Finds the code with a marker that is gone in one file, and new in
    /// another. Each marker counts once.
    fn match_code(&mut self, old: &[Placed<'a>], new: &[Placed<'a>]) {
        // More of them than on the other side.
        let count = |marks: &[Placed<'a>], others: &[Placed<'a>]| {
            let mut more: HashMap<(usize, Same<'a>), (usize, Code)> = HashMap::new();
            for (it, code) in marks.iter().filter_map(|it| Some((it, it.mark.code?))) {
                let key = (it.file, (does(it.mark), code.print));
                more.entry(key).or_insert((0, code)).0 += 1;
            }
            for (it, code) in others.iter().filter_map(|it| Some((it, it.mark.code?))) {
                let key = (it.file, (does(it.mark), code.print));
                if let Some((count, _)) = more.get_mut(&key) {
                    *count = count.saturating_sub(1);
                }
            }
            more.retain(|_, (count, _)| *count > 0);
            more
        };
        let mut gone: HashMap<Same<'a>, Vec<(usize, usize, Code)>> = HashMap::new();
        for ((file, same), (count, code)) in count(old, new) {
            gone.entry(same).or_default().push((file, count, code));
        }
        for files in gone.values_mut() {
            files.sort_unstable_by_key(|(file, ..)| *file);
        }
        let files: HashSet<usize> = gone.values().flatten().map(|(file, ..)| *file).collect();
        let lines: HashMap<usize, Lines> = files
            .into_iter()
            .map(|file| (file, self.count_lines(file)))
            .collect();
        let mut came: Vec<_> = count(new, old).into_iter().collect();
        came.sort_unstable_by_key(|((file, _), _)| *file);
        for ((file, same), (mut wanted, _)) in came {
            let Some(from) = gone.get_mut(&same) else {
                continue;
            };
            from.retain(|(file, _, code)| self.is_code_gone(*file, code, &lines[file]));
            for (old_file, count, _) in from {
                let moved = wanted.min(*count);
                if moved > 0 {
                    wanted -= moved;
                    *count -= moved;
                    *self.came.entry((file, same)).or_default() += moved;
                    *self.left.entry((*old_file, same)).or_default() += moved;
                }
            }
        }
    }

    fn count_lines(&self, file: usize) -> Lines {
        let Sides { was, now } = &self.compared.sides[file];
        let mut counts = Lines::new();
        for (_, line) in &was.reading.lines {
            counts.entry(*line).or_default().0 += 1;
        }
        for (_, line) in &now.reading.lines {
            counts.entry(*line).or_default().1 += 1;
        }
        counts
    }

    /// Whether most lines of this code are no longer in the file, or fewer times
    /// than before.
    fn is_code_gone(&self, file: usize, code: &Code, counts: &Lines) -> bool {
        let old = &self.compared.sides[file].was.reading.lines;
        let first = old.partition_point(|(at, _)| *at < code.range.0);
        let end = old.partition_point(|(at, _)| *at < code.range.1);
        if !self.may_take(end - first) {
            return false;
        }
        let is_gone =
            |(_, line): &&(usize, u64)| counts.get(line).is_some_and(|(before, now)| now < before);
        let gone = old[first..end].iter().filter(is_gone).count();
        2 * gone > end - first
    }

    /// Whether every test that this new marker holds back has the same code as
    /// before, and was held back in the same way.
    fn has_same_tests(&self, it: &Placed<'a>) -> bool {
        let mark = it.mark;
        // These are about all code, and not only about the tests in it.
        if matches!(mark.kind, WeakKind::LintOff | WeakKind::CoverageOut) {
            return false;
        }
        let (from, to) = match (&mark.about, mark.range) {
            (_, Some(range)) => range,
            (About::File, None) => (0, OPEN),
            // There can be several with one name, but one is around the marker.
            (About::Test(_), None) => (mark.at, mark.at),
            (About::Code(_), None) => return false,
        };
        if mark.kind == WeakKind::OnlySomeTests && !self.of_one_source.contains(&it.file) {
            return false;
        }
        if mark.range.is_none() && mark.about != About::File {
            return self.own_test(it).is_some_and(|i| self.was_held(i, mark));
        }
        let start = |i: &usize| place(self.compared, *i);
        let first = self.tests.partition_point(|i| start(i) < (it.file, from));
        let end = self.tests.partition_point(|i| start(i) < (it.file, to));
        let tests = &self.tests[first..end];
        !tests.is_empty()
            && self.may_take(tests.len())
            && tests.iter().all(|&i| self.was_held(i, mark))
    }

    /// The test of a marker that is about one.
    fn own_test(&self, it: &Placed<'a>) -> Option<usize> {
        let About::Test(name) = &it.mark.about else {
            return None;
        };
        let is_it = |i: &&usize| {
            let new = &self.compared.new[**i];
            new.file == it.file && new.test.group == it.mark.group && new.test.name == *name
        };
        let start = |i: &usize| place(self.compared, *i);
        // A marker in the code of a test comes after its start, one before it
        // belongs to the next.
        let next = self
            .tests
            .partition_point(|i| start(i) <= (it.file, it.mark.at));
        let before = self.tests[..next].iter().rev().take(MAX_READS);
        let after = self.tests[next..].iter().take(MAX_READS);
        before.chain(after).find(is_it).copied()
    }

    fn was_held(&self, i: usize, mark: &'a Mark) -> bool {
        let Some(old) = self.compared.pairs.old_of[i].map(|old| &self.compared.old[old]) else {
            return false;
        };
        let body = |test: &super::reading::Test| test.body.as_ref().map(|body| body.print);
        let is_same = body(old.test).is_some() && body(old.test) == body(self.compared.new[i].test);
        let name = name_of(old);
        let (from, to) = old.test.span;
        let is_marked = self
            .old_names
            .get(&(name, does(mark)))
            .is_some_and(|places| {
                let first = places.partition_point(|at| *at < from);
                !self.shared_names.contains(&name) || places.get(first).is_some_and(|at| *at < to)
            });
        let ranges = self.old_ranges.get(&(old.file, does(mark)));
        is_same && (is_marked || ranges.is_some_and(|ranges| is_in(ranges, old.test.span.0)))
    }

    fn may_take(&self, steps: usize) -> bool {
        work::add(steps);
        let left = self.steps_left.get().checked_sub(steps);
        self.steps_left.set(left.unwrap_or(0));
        left.is_some()
    }
}

fn name_of<'a>(test: &Found<'a>) -> Name<'a> {
    (test.file, test.test.group, &*test.test.name)
}

fn of_one_source(compared: &Compared) -> HashSet<usize> {
    let mut sources: HashMap<usize, HashSet<Option<usize>>> = HashMap::new();
    for (new, old) in compared.new.iter().zip(&compared.pairs.old_of) {
        let old = old.map(|old| compared.old[old].file);
        sources.entry(new.file).or_default().insert(old);
    }
    let is_one = |of: &HashSet<Option<usize>>| of.len() == 1 && !of.contains(&None);
    let files = sources.into_iter().filter(|(_, of)| is_one(of));
    files.map(|(file, _)| file).collect()
}

/// The file of a new test, and where it starts there.
fn place(compared: &Compared, i: usize) -> (usize, usize) {
    let new = &compared.new[i];
    (new.file, new.test.span.0)
}

/// Whether one was left, which counts as used then.
pub(super) fn take<K: Eq + std::hash::Hash>(counts: &mut HashMap<K, usize>, key: &K) -> bool {
    let count = counts.get_mut(key).filter(|count| **count > 0);
    count.map(|count| *count -= 1).is_some()
}
