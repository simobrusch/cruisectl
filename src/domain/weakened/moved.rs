//! Which test of the new files is which one of the old.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

use super::Text;
use super::body::Body;
use super::digest::Digest;
use super::reading::{Place, Test};

/// A test and where it is.
pub(super) struct Found<'a> {
    pub file: usize,
    /// Tests of one language can't move to another one.
    pub language: usize,
    pub place: Place,
    /// Whether this file had tests before under the same path. Then the runner
    /// looks into it, whatever its name is.
    pub is_known: bool,
    pub test: &'a Test,
}

impl Found<'_> {
    /// Its code as a part of an ID. Without it, a yes would count for any other code too.
    pub(super) fn print(&self) -> String {
        let print = self.test.body.as_ref().map(|body| body.print);
        print.map_or_else(String::new, |print| Digest::default().with(&print).hex())
    }

    /// The test as it is written in its file.
    pub(super) fn text<'t>(&self, file: Option<&'t Text>) -> &'t str {
        let (from, to) = self.test.bytes;
        match file {
            Some(Text::Whole(text)) => text.get(from..to).unwrap_or_default(),
            _ => "",
        }
    }
}

/// For each test the index of the same one on the other side.
pub(super) struct Pairs {
    pub new_of: Vec<Option<usize>>,
    pub old_of: Vec<Option<usize>>,
    /// New tests that have most of the old one in them, but more was changed.
    pub grown: HashSet<usize>,
}

/// How many new tests of a file an old one is compared with.
const MAX_COMPARED: usize = 64;
/// How many percent of the code stay the same if a test gets another name and
/// is changed at once.
const SIMILAR: usize = 60;
/// Shorter tests look alike without being the same.
const MIN_TOKENS: usize = 20;
/// How many percent of the lines are still there if much was added.
const KEPT: usize = 80;
/// The same as `MIN_TOKENS` for these.
const MIN_KEPT_TOKENS: usize = 60;

/// The same name in the same group and file fits best, then the same code in this
/// file, then the same name elsewhere, best with the same checks, and at last the same code anywhere.
pub(super) fn pair<'a>(old: &'a [Found<'a>], new: &'a [Found<'a>]) -> Pairs {
    let mut pairs = Pairs {
        new_of: vec![None; old.len()],
        old_of: vec![None; new.len()],
        grown: HashSet::new(),
    };
    let place = |it: &Found| (it.language, it.file);
    let print = |it: &Found| {
        let body = it.test.body.as_ref().filter(|body| body.idle.is_none())?;
        Some((it.language, body.print))
    };
    let in_group = |it: &'a Found<'a>| (place(it), it.test.group, &it.test.name);
    // Two tests of a group can have the same name.
    pairs.add(old, new, |it| Some((in_group(it), print(it)?)));
    pairs.add(old, new, |it| Some(in_group(it)));
    pairs.add(old, new, |it| Some((place(it), &it.test.name)));
    pairs.add(old, new, |it| Some((it.file, print(it)?)));
    pairs.add(old, new, |it| Some((&it.test.name, print(it)?)));
    // Many classes have a test with a name such as `fails_for_null`.
    let checks = |it: &'a Found<'a>| {
        let body = it
            .test
            .body
            .as_ref()
            .filter(|body| !body.checks.is_empty())?;
        Some((it.language, &body.checks))
    };
    pairs.add(old, new, |it| Some((&it.test.name, checks(it)?)));
    pairs.add(old, new, |it| Some((it.language, &it.test.name)));
    pairs.add(old, new, print);
    pairs.add_similar(old, new, likeness, SIMILAR);
    let before = pairs.old_of.clone();
    pairs.add_similar(old, new, part, KEPT);
    let all = pairs.old_of.iter().zip(&before).enumerate();
    let grown = all.filter(|(_, (now, before))| now != before);
    pairs.grown = grown.map(|(i, _)| i).collect();
    pairs
}

impl Pairs {
    /// Finds tests with another name whose code changed only a little. Whether
    /// they check less than before is a question for later, as for a test that
    /// keeps its name.
    fn add_similar(
        &mut self,
        old: &[Found],
        new: &[Found],
        likeness: fn(&Found, &Found) -> usize,
        enough: usize,
    ) {
        let mut free: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, test) in new.iter().enumerate() {
            if self.old_of[i].is_none() {
                free.entry(test.file).or_default().push(i);
            }
        }
        for (i, test) in old.iter().enumerate() {
            if self.new_of[i].is_some() {
                continue;
            }
            let Some(others) = free.get_mut(&test.file) else {
                continue;
            };
            let best = others
                .iter()
                .take(MAX_COMPARED)
                .enumerate()
                .filter(|(_, other)| still_runs(test, &new[**other]))
                .map(|(at, other)| (likeness(test, &new[*other]), at))
                // Of equals the first.
                .max_by_key(|(likeness, at)| (*likeness, Reverse(*at)));
            if let Some((likeness, at)) = best
                && likeness >= enough
            {
                let other = others.remove(at);
                self.new_of[i] = Some(other);
                self.old_of[other] = Some(i);
            }
        }
    }

    /// Pairs those that are left and have the same key, in their order.
    fn add<'a, K: Eq + Hash>(
        &mut self,
        old: &'a [Found],
        new: &'a [Found],
        key: impl Fn(&'a Found<'a>) -> Option<K>,
    ) {
        let mut free: HashMap<K, VecDeque<usize>> = HashMap::new();
        for (i, test) in new.iter().enumerate() {
            if self.old_of[i].is_none()
                && let Some(key) = key(test)
            {
                free.entry(key).or_default().push_back(i);
            }
        }
        for (i, test) in old.iter().enumerate() {
            if self.new_of[i].is_some() {
                continue;
            }
            let queue = key(test).and_then(|key| free.get_mut(&key));
            let Some(queue) = queue else { continue };
            if let Some(&other) = queue.front()
                && still_runs(test, &new[other])
            {
                queue.pop_front();
                self.new_of[i] = Some(other);
                self.old_of[other] = Some(i);
            }
        }
    }
}

fn likeness(old: &Found, new: &Found) -> usize {
    let Some((was, now)) = bodies(old, new) else {
        return 0;
    };
    if was.tokens < MIN_TOKENS || !is_known(was, now) {
        return 0;
    }
    was.likeness(now)
}

/// How much of the old test is in the new one.
fn part(old: &Found, new: &Found) -> usize {
    let Some((was, now)) = bodies(old, new) else {
        return 0;
    };
    if was.tokens < MIN_KEPT_TOKENS || !is_known(was, now) {
        return 0;
    }
    was.part_in(now)
}

/// Without any assertion, nobody knows what a test is for.
fn is_known(was: &Body, now: &Body) -> bool {
    !(was.checks.is_empty() && now.checks.is_empty())
}

fn bodies<'a>(old: &'a Found, new: &'a Found) -> Option<(&'a Body, &'a Body)> {
    Some((old.test.body.as_ref()?, new.test.body.as_ref()?))
}

/// A runner that found the old file may not look into the new one, or not into
/// the class where the test is now.
fn still_runs(old: &Found, new: &Found) -> bool {
    let is_in_place = new.place >= old.place || new.is_known;
    is_in_place && (new.test.is_sure || !old.test.is_sure)
}
