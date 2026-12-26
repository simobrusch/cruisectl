//! What became of the tests that are still there: whether they check as much as
//! before.

use std::collections::{HashMap, HashSet};

use super::along::take;
use super::checks::Check;
use super::code::Compared;
use super::differ::{Diff, Loss};
use super::moved::Found;
use super::{Judged, Note, NoteKind, Text, WeakKind, Weakened, words};

/// How many assertions a finding shows.
const MAX_SHOWN: usize = 20;
/// How many bytes of each.
const MAX_BYTES: usize = 1000;

/// How many functions with the same assertion are looked up in a test.
const MAX_HOMES: usize = 16;

/// An assertion in a language.
type Key = (usize, u32);

/// A test on both sides.
struct Pair<'a> {
    /// Its index among the new ones.
    at: usize,
    old: &'a Found<'a>,
    new: &'a Found<'a>,
    diff: Diff<'a>,
}

impl Compared<'_> {
    pub(super) fn kept_checks(&self, judged: &mut [Judged]) {
        let mut pairs = Vec::new();
        for (at, new) in self.new.iter().enumerate() {
            let Some(old) = self.pairs.old_of[at].map(|old| &self.old[old]) else {
                continue;
            };
            let (Some(was), Some(now)) = (&old.test.body, &new.test.body) else {
                continue;
            };
            if let Some(code) = now.idle.as_ref().filter(|_| was.idle.is_none()) {
                let (path, name) = (&self.files[new.file].path, &new.test.name);
                let place = format!("empty\n{}", old.print());
                let gone = Weakened::new(WeakKind::TestGone, path, [name, code], &place);
                let gone = gone.at(Some(new.test.line)).saying(words::empty(name));
                judged[new.file].weakened.push(gone);
                continue;
            }
            let diff = Diff::of(&old.test.checks, &new.test.checks);
            pairs.push(Pair { at, old, new, diff });
        }
        self.without_moved(&mut pairs);
        let helpers = Helpers::of(self);
        for pair in &pairs {
            self.judge_pair(pair, &helpers, judged);
        }
    }

    /// An assertion that came to another test is not lost, and neither is one in a
    /// function that its test calls. In the other test it can't take the place of
    /// one that is.
    fn without_moved(&self, pairs: &mut [Pair]) {
        let mut free: HashMap<Key, usize> = HashMap::new();
        let mut add = |language: usize, check: &Check| {
            *free.entry((language, check.number)).or_default() += 1;
        };
        for pair in &*pairs {
            let came = pair.diff.came.iter();
            came.for_each(|check| add(pair.new.language, check));
        }
        for (new, old) in self.new.iter().zip(&self.pairs.old_of) {
            if old.is_none() {
                let checks = new.test.checks.iter();
                checks.for_each(|check| add(new.language, check));
            }
        }
        let helpers = self.new_in_helpers();
        let mut taken: HashMap<Key, usize> = HashMap::new();
        for pair in &mut *pairs {
            let language = pair.old.language;
            let body = pair.new.test.body.as_ref();
            pair.diff.lost.retain(|check| {
                let key = (language, check.number);
                let is_moved = take(&mut free, &key);
                if is_moved {
                    *taken.entry(key).or_default() += 1;
                }
                let mut homes = helpers.get(&key).into_iter().flatten().take(MAX_HOMES);
                !is_moved && !homes.any(|home| body.is_some_and(|body| body.has_word(*home)))
            });
        }
        for pair in pairs {
            let language = pair.new.language;
            let came = &mut pair.diff.came;
            came.retain(|check| !take(&mut taken, &(language, check.number)));
        }
    }

    /// The new assertions outside of tests, each with the names of the functions
    /// that have it.
    fn new_in_helpers(&self) -> HashMap<Key, Vec<u32>> {
        let mut homes: HashMap<Key, Vec<u32>> = HashMap::new();
        for sides in self.sides {
            if let Some(language) = sides.now.language {
                let diff = Diff::of(&sides.was.reading.checks, &sides.now.reading.checks);
                for check in diff.came {
                    let homes = homes.entry((language, check.number)).or_default();
                    homes.extend(check.home);
                }
            }
        }
        homes
    }

    fn judge_pair(&self, pair: &Pair, helpers: &Helpers, judged: &mut [Judged]) {
        let Pair { new, diff, .. } = pair;
        let mut loss = diff.judge();
        if !loss.gone.is_empty() && helpers.help(pair) {
            loss.other += loss.gone.len();
            loss.gone.clear();
        }
        if !loss.gone.is_empty() {
            let (file, found) = self.lost_checks(pair, &loss);
            judged[file].weakened.push(found);
            return;
        }
        if let Some((kind, words)) = self.change(pair, loss.other) {
            judged[new.file].notes.push(Note {
                kind,
                path: self.files[new.file].path.clone(),
                line: Some(new.test.line),
                words,
            });
        }
    }

    fn lost_checks(&self, Pair { old, new, .. }: &Pair, loss: &Loss) -> (usize, Weakened) {
        let was = shown(self.files[old.file].was.as_ref(), &loss.gone);
        let now = shown(self.files[new.file].now.as_ref(), &loss.weaker);
        let (name, path) = (&new.test.name, &self.files[new.file].path);
        let (before, after) = (old.test.checks.len(), new.test.checks.len());
        let mut place = format!("checks\n{name}\n{}", loss.gone.len());
        if is_elsewhere(old, new) {
            place = format!("{place}\n{}\n{path}", self.files[old.file].path);
        }
        let found = |file: usize, line, words| {
            let path = &self.files[file].path;
            let found = Weakened::new(WeakKind::TestWeaker, path, [&was, &now], &place);
            (file, found.at(Some(line)).saying(words))
        };
        if is_elsewhere(old, new) && after < before {
            let words = words::weaker_elsewhere(name, path, before, after);
            return found(old.file, old.test.line, words);
        }
        let words = if loss.weaker.is_empty() {
            words::lost_checks(name, loss.gone.len())
        } else {
            words::weaker_checks(name)
        };
        found(new.file, new.test.line, words)
    }

    /// What else is worth a note. `other` assertions stand in the place of
    /// old ones.
    fn change(&self, pair: &Pair, other: usize) -> Option<(NoteKind, String)> {
        let Pair { at, old, new, diff } = pair;
        let (was, now) = (old.test.body.as_ref()?, new.test.body.as_ref()?);
        let (name, old_name) = (&new.test.name, &old.test.name);
        let is_same =
            was.checks == now.checks && (!now.checks.is_empty() || was.print == now.print);
        if self.pairs.grown.contains(at) {
            let (before, after) = (was.checks.len(), now.checks.len());
            let words = words::grown_test((old_name, before), (name, after));
            return Some((NoteKind::Unsure, words));
        }
        if is_elsewhere(old, new) && !is_same {
            let words = words::other_test(name, &self.files[old.file].path);
            return Some((NoteKind::AssertionsRemoved, words));
        }
        if other > 0 {
            return Some((NoteKind::Unsure, words::replaced_checks(name)));
        }
        if diff.has_doubts {
            return Some((NoteKind::Unsure, words::doubtful_checks(name)));
        }
        if now.checks.is_empty() && was.checks.is_empty() && 2 * now.tokens < was.tokens {
            return Some((NoteKind::AssertionsRemoved, words::less_code(name)));
        }
        let is_other = old_name != name && was.checks != now.checks;
        is_other.then(|| {
            let words = words::other_checks(old_name, name);
            (NoteKind::AssertionsRemoved, words)
        })
    }
}

/// The same name in another file, which may be another test.
fn is_elsewhere(old: &Found, new: &Found) -> bool {
    new.file != old.file && old.test.name == new.test.name
}

/// The functions outside of tests in the new files.
struct Helpers {
    defined: HashSet<Key>,
    /// Those with an assertion.
    checking: HashSet<Key>,
}

impl Helpers {
    fn of(compared: &Compared) -> Self {
        let mut all = Self {
            defined: HashSet::new(),
            checking: HashSet::new(),
        };
        for sides in compared.sides {
            let Some(language) = sides.now.language else {
                continue;
            };
            let helpers = &sides.now.reading.helpers;
            all.defined
                .extend(helpers.defined.iter().map(|name| (language, *name)));
            all.checking
                .extend(helpers.checking.iter().map(|name| (language, *name)));
        }
        all
    }

    /// Whether a test calls something new that checks for it: a helper in the
    /// changed files with an assertion, or one from elsewhere whose name says so.
    fn help(&self, Pair { old, new, .. }: &Pair) -> bool {
        let (Some(was), Some(now)) = (&old.test.body, &new.test.body) else {
            return false;
        };
        now.new_words(was).any(|word| {
            let key = (new.language, word);
            self.checking.contains(&key)
                || new.test.calls.contains(&word) && !self.defined.contains(&key)
        })
    }
}

/// Assertions as they are written.
fn shown(text: Option<&Text>, checks: &[&Check]) -> String {
    let Some(Text::Whole(source)) = text else {
        return String::new();
    };
    let one = |check: &&Check| {
        let (from, to) = check.bytes;
        super::scan::start_of(&source[from..to], MAX_BYTES).to_string()
    };
    let mut checks = checks.to_vec();
    checks.sort_by_key(|check| check.at);
    let texts: Vec<_> = checks.iter().take(MAX_SHOWN).map(one).collect();
    texts.join("\n")
}
