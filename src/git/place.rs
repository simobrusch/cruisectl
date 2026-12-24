//! Finds out whether one place of a file has what main has changed there.
//!
//! It compares lines. Main's new lines have to be there, and those that main has
//! deleted may not. A line that both sides have changed can't be there as main
//! has it, so there it is enough that the words of main's change are there.
//! Whatever nobody can tell counts as missing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::hunks::Lines;
use super::text_lines::{Counts, differences, has_words, more_in, plain, tokens, words};

/// So many words a line needs to tell that it was moved, and isn't another one.
const TELLING_WORDS: usize = 3;

/// Lines of main that a place lacks, and lines that main has deleted but that
/// are still there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Lacks<'a> {
    pub added: Lines<'a>,
    pub removed: Lines<'a>,
}

impl Lacks<'_> {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    pub fn has_words(&self) -> bool {
        self.lines().any(has_words)
    }

    pub fn is_blank(&self) -> bool {
        self.lines().all(|line| line.trim_ascii().is_empty())
    }

    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        self.added.iter().chain(&self.removed).copied()
    }
}

/// Four versions of a whole file.
#[derive(Clone, Debug, Default)]
pub(super) struct InFile {
    /// As the solution calls it.
    pub path: PathBuf,
    pub ours: Counts,
    pub main: Counts,
    pub now: Counts,
}

impl InFile {
    /// Whether a new line of main has come to another place of the file.
    pub fn has_new(&self, line: &[u8]) -> bool {
        let main = self.main.get(line);
        main > self.ours.get(line) && self.now.get(line) >= main
    }
}

/// Lines that the solution has in a file where neither side has them, such as a
/// function that was moved there. Each is found only once.
#[derive(Clone, Debug, Default)]
pub(super) struct Elsewhere {
    added: InFiles,
    removed: InFiles,
}

impl Elsewhere {
    /// Notes what the solution has changed in a file, compared with all others.
    pub fn note(&mut self, path: &Path, now: &Counts, others: &[&Counts]) {
        for (line, count) in now.iter() {
            let known = others.iter().map(|other| other.get(line)).max();
            add(&mut self.added, line, path, count, known.unwrap_or(0));
        }
        for (line, count) in others.first().into_iter().flat_map(|first| first.iter()) {
            add(&mut self.removed, line, path, count, now.get(line));
        }
    }

    /// The lines that aren't in another file either.
    pub fn without_moved<'a>(&mut self, lines: Lines<'a>, path: &Path) -> Lines<'a> {
        let (moved, left): (Lines<'_>, Lines<'_>) = lines
            .iter()
            .partition(|line| take(&mut self.added, &plain(line), path));
        // Lines such as `return None;` are new in many places.
        let is_telling = |line: &&[u8]| words(line).count() >= TELLING_WORDS;
        if moved.iter().any(is_telling) {
            left
        } else {
            lines
        }
    }

    pub fn take_removed(&mut self, line: &[u8], path: &Path) -> bool {
        take(&mut self.removed, line, path)
    }
}

type InFiles = HashMap<Vec<u8>, Vec<(PathBuf, usize)>>;

fn add(all: &mut InFiles, line: &[u8], path: &Path, count: usize, known: usize) {
    if count > known && has_words(line) {
        let files = all.entry(line.to_vec()).or_default();
        files.push((path.to_path_buf(), count - known));
    }
}

fn take(all: &mut InFiles, line: &[u8], path: &Path) -> bool {
    let mut files = all.get_mut(line).into_iter().flatten();
    let file = files.find(|(file, count)| file != path && *count > 0);
    file.map(|(_, count)| *count -= 1).is_some()
}

/// The versions of one place. `now` is the solution.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place<'a, 'b> {
    pub base: &'b [&'a [u8]],
    pub main: &'b [&'a [u8]],
    pub ours: &'b [&'a [u8]],
    pub now: &'b [&'a [u8]],
}

struct PlaceCounts {
    base: Counts,
    main: Counts,
    ours: Counts,
    now: Counts,
}

impl<'a> Place<'a, '_> {
    /// `None` if it would take too long to find out.
    pub fn lacks(
        &self,
        file: &InFile,
        elsewhere: &mut Elsewhere,
        until: Instant,
    ) -> Option<Lacks<'a>> {
        let counts = PlaceCounts {
            base: Counts::of(self.base),
            main: Counts::of(self.main),
            ours: Counts::of(self.ours),
            now: Counts::of(self.now),
        };
        let new = more_in(self.main, self.base);
        let gone = more_in(self.base, self.main);
        let mut added = self.added(&new, &counts, file, elsewhere);
        if added.is_empty() {
            added = self.moved(&counts, until)?;
        }
        let is_there = |line: &&&[u8]| {
            let line = plain(line);
            let ours = counts
                .ours
                .get(&line)
                .saturating_sub(counts.base.get(&line));
            let is_gone = counts.main.get(&line) < counts.base.get(&line);
            is_gone && has_words(&line) && counts.now.get(&line) > counts.main.get(&line) + ours
        };
        let removed = gone.iter().filter(is_there).copied().collect();
        let lacks = Lacks { added, removed };
        // Nothing of main tells whether anybody has looked at this.
        let is_unclear = !new.iter().any(|line| has_words(line)) && self.is_unchanged(&counts);
        if !lacks.is_empty() || !is_unclear {
            return Some(lacks);
        }
        let mut words = gone.iter().filter(|line| has_words(line)).peekable();
        let is_elsewhere = words.peek().is_some()
            && words.all(|line| elsewhere.take_removed(&plain(line), &file.path));
        Some(match (is_elsewhere, new.is_empty() && gone.is_empty()) {
            (true, _) => Lacks::default(),
            (false, true) => Lacks {
                added: self.main.to_vec(),
                removed: Vec::new(),
            },
            (false, false) => Lacks {
                added: new,
                removed: gone,
            },
        })
    }

    /// Whether it is as before the merge, or still has something that main has
    /// deleted.
    fn is_unchanged(&self, counts: &PlaceCounts) -> bool {
        if self.now == self.main {
            return false;
        }
        let is_left = |line: &&[u8]| {
            let line = plain(line);
            !line.is_empty() && counts.ours.get(&line) <= counts.base.get(&line)
        };
        self.now == self.ours || (self.main.is_empty() && self.now.iter().any(is_left))
    }

    /// Those of main's new lines that aren't there.
    fn added(
        &self,
        new: &[&'a [u8]],
        counts: &PlaceCounts,
        file: &InFile,
        elsewhere: &mut Elsewhere,
    ) -> Lines<'a> {
        let now: HashSet<&[u8]> = self.now.iter().copied().collect();
        let old: Vec<(Vec<u8>, &[u8])> =
            self.base.iter().map(|line| (plain(line), *line)).collect();
        let is_old = |line: &[u8]| {
            let mut same = old.iter().filter(|(old, _)| old == line);
            same.any(|(_, old)| now.contains(old))
        };
        let mut joined = None;
        let mut is_missing = |line: &&&'a [u8]| {
            let key = plain(line);
            if key.is_empty() {
                return false;
            }
            if counts.main.get(&key) <= counts.base.get(&key) {
                // Main has only changed the space.
                return !now.contains(**line) && is_old(&key);
            }
            if counts.now.get(&key) >= counts.main.get(&key) || file.has_new(&key) {
                return false;
            }
            let joined = joined.get_or_insert_with(|| Joined::of(self));
            !joined.has(line)
        };
        let missing: Lines<'a> = new.iter().filter(&mut is_missing).copied().collect();
        let missing = elsewhere.without_moved(missing, &file.path);
        let has_text = |lines: &[&[u8]]| lines.iter().any(|line| has_words(line));
        // A bracket alone says nothing, unless main has added nothing else.
        if has_text(&missing) || !has_text(new) {
            return missing;
        }
        Vec::new()
    }

    /// Lines that main has only moved within this place, and that are in the old
    /// order.
    fn moved(&self, counts: &PlaceCounts, until: Instant) -> Option<Lines<'a>> {
        let is_once = |line: &Vec<u8>| {
            let all = [&counts.base, &counts.main, &counts.now];
            has_words(line) && all.iter().all(|counts| counts.get(line) == 1)
        };
        let of = |lines: &[&'a [u8]]| {
            let lines = lines.iter().map(|line| (plain(line), *line));
            lines.filter(|(line, _)| is_once(line)).collect::<Vec<_>>()
        };
        let at = |lines: &[&'a [u8]]| {
            let lines = of(lines).into_iter().enumerate();
            let lines = lines.map(|(at, (line, _))| (line, at));
            lines.collect::<HashMap<Vec<u8>, usize>>()
        };
        let main = of(self.main);
        let names = |lines: Vec<(Vec<u8>, &[u8])>| {
            lines.into_iter().map(|(line, _)| line).collect::<Vec<_>>()
        };
        let changed = differences(&names(of(self.base)), &names(main.clone()), until)?;
        let (base, now) = (at(self.base), at(self.now));
        let is_as_before = |moved: usize| {
            let (line, _) = &main[moved];
            main.iter().enumerate().any(|(other, (name, _))| {
                let before = base[line] < base[name];
                before != (moved < other) && before == (now[line] < now[name]) && other != moved
            })
        };
        let moved = changed.into_iter().flat_map(|(_, new)| new);
        let mut lost = Vec::new();
        for moved in moved {
            if Instant::now() >= until {
                return None;
            }
            if is_as_before(moved) {
                lost.push(main[moved].1);
            }
        }
        Some(lost)
    }
}

type TokenCounts<'a> = HashMap<&'a [u8], usize>;

fn token_counts<'a>(lines: &[&'a [u8]]) -> TokenCounts<'a> {
    let mut counts = HashMap::new();
    for token in lines.iter().flat_map(|line| tokens(line)) {
        *counts.entry(token).or_default() += 1;
    }
    counts
}

/// Tells whether a line of main is in lines that have the changes of both sides.
struct Joined<'a> {
    base: TokenCounts<'a>,
    main: TokenCounts<'a>,
    ours: TokenCounts<'a>,
    now: TokenCounts<'a>,
    /// The lines that are of neither side, all together and one by one. Each can
    /// stand for one line of main only.
    new: TokenCounts<'a>,
    left: Vec<TokenCounts<'a>>,
}

impl<'a> Joined<'a> {
    fn of(place: &Place<'a, '_>) -> Self {
        let known = Counts::of(&[place.base, place.main, place.ours].concat());
        let new = place.now.iter().copied();
        let new: Lines<'a> = new.filter(|line| known.get(&plain(line)) == 0).collect();
        Self {
            base: token_counts(place.base),
            main: token_counts(place.main),
            ours: token_counts(place.ours),
            now: token_counts(place.now),
            left: new.iter().map(|line| token_counts(&[line])).collect(),
            new: token_counts(&new),
        }
    }

    fn has(&mut self, line: &[u8]) -> bool {
        let line = token_counts(&[line]);
        if let Some(at) = self.left.iter().position(|new| self.is_in(&line, new)) {
            self.left.swap_remove(at);
            return true;
        }
        self.has_own(&line) && self.is_all_in(&line, &self.new)
    }

    /// Whether the line has words that only main has here, and the solution has
    /// all of them as often as main.
    fn has_own(&self, line: &TokenCounts<'_>) -> bool {
        let is_own = |token: &&&[u8]| count(&self.base, token) + count(&self.ours, token) == 0;
        let own: Vec<&&[u8]> = line.keys().filter(is_own).collect();
        let is_there = |token: &&&[u8]| count(&self.now, token) >= count(&self.main, token);
        // A sign can be in any line.
        own.iter().any(|token| has_words(token)) && own.iter().all(is_there)
    }

    /// Whether this new line has all of the line of main, and nothing that main has
    /// taken away.
    fn is_in(&self, line: &TokenCounts<'_>, new: &TokenCounts<'_>) -> bool {
        let gone = |token: &&&[u8]| count(&self.base, token) > count(&self.main, token);
        // As often as main still has it here is fine, and what we have added.
        let is_left = |token: &&[u8]| {
            let by_us = count(&self.ours, token).saturating_sub(count(&self.base, token));
            count(new, token) > count(line, token) + by_us
        };
        let has_change = self.base.keys().any(|token| gone(&token))
            || line.keys().any(|token| self.is_new(token));
        has_change && self.is_all_in(line, new) && !self.base.keys().filter(gone).any(is_left)
    }

    /// Whether all words of the line are there. What we have taken away may be gone.
    fn is_all_in(&self, line: &TokenCounts<'_>, new: &TokenCounts<'_>) -> bool {
        line.iter().all(|(token, times)| {
            let by_us = count(&self.base, token) > count(&self.ours, token);
            count(new, token) >= *times || (by_us && !self.is_new(token))
        })
    }

    fn is_new(&self, token: &[u8]) -> bool {
        count(&self.main, token) > count(&self.base, token)
    }
}

fn count(all: &TokenCounts<'_>, token: &[u8]) -> usize {
    all.get(token).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests;
