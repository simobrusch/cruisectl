//! Finds our versions of lines that main has deleted.
//!
//! Main can delete a line and change the one next to it, and then Git shows both as
//! one change. Likewise we can have added lines next to the one that we have
//! changed. So the words tell which line is which one, and where they don't, it
//! counts as deleted, or as a version of it.

use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

use super::joined::LONGEST;
use super::text_lines::{Alignment, Counts, Gap, is_quiet, key, tokens};

/// With more pairs of lines than that, nobody can tell which one is which.
const MOST_PAIRS: usize = 1_000_000;

/// Our lines in the place of old ones that main has deleted.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Versions {
    /// So many old lines are deleted there.
    pub count: usize,
    pub ours: Vec<usize>,
}

/// The versions of a text, and what each side has changed.
pub(super) struct Sides<'a, 'b> {
    pub base: &'b [&'a [u8]],
    pub main: &'b [&'a [u8]],
    pub ours: &'b [&'a [u8]],
    pub by_main: &'b [Gap],
    pub by_us: &'b [Gap],
}

impl Sides<'_, '_> {
    /// `None` if it would take too long to find out.
    pub fn of_deleted(&self, until: Instant) -> Option<Vec<Versions>> {
        let deleted = self.deleted(until)?;
        let mut all = Vec::new();
        for (old, new) in self.by_us {
            let count = deleted[old.clone()].iter().filter(|is| **is).count();
            if count == 0 || new.is_empty() {
                continue;
            }
            let ours = self.of_gap(&deleted, (old, new), until)?;
            all.push(Versions { count, ours });
        }
        Some(all)
    }

    /// Whether main has deleted each old line, instead of changing or moving it.
    fn deleted(&self, until: Instant) -> Option<Vec<bool>> {
        let [in_base, in_main] = [self.base, self.main].map(Counts::of_lines);
        let mut deleted = vec![false; self.base.len()];
        for (old, new) in self.by_main {
            let is_replaced = old.len() == 1 && !new.is_empty();
            let next = self
                .by_us
                .partition_point(|(ours, _)| ours.end <= old.start);
            let is_touched = self
                .by_us
                .get(next)
                .is_some_and(|(ours, _)| ours.start < old.end);
            if is_replaced || !is_touched {
                continue;
            }
            let (from, to) = (&self.base[old.clone()], &self.main[new.clone()]);
            let pairs = pairs(from, to, until)?;
            for (at, pair) in old.clone().zip(&pairs.new) {
                let line = self.base[at];
                let is_gone = in_main.get(key(line)) < in_base.get(key(line));
                let is_told = new.is_empty() || !is_quiet(line);
                deleted[at] = pair.is_none() && is_gone && is_told;
            }
        }
        Some(deleted)
    }

    fn of_gap(
        &self,
        deleted: &[bool],
        (old, new): (&Range<usize>, &Range<usize>),
        until: Instant,
    ) -> Option<Vec<usize>> {
        let ours = &self.ours[new.clone()];
        let pairs = pairs(&self.base[old.clone()], ours, until)?;
        let words: Vec<Words<'_>> = ours.iter().map(|line| Words::of(line)).collect();
        // Without a line that is clearly the new version of a deleted one, each of
        // ours can be.
        let mut gone = Vec::new();
        let mut is_unclear = false;
        let mut told: HashSet<&[u8]> = HashSet::new();
        for at in old.clone().filter(|at| deleted[*at]) {
            if Instant::now() >= until {
                return None;
            }
            let old = Words::of(self.base[at]);
            is_unclear |= !words.iter().any(|new| new.likeness(&old).is_some());
            told.extend(old.all.iter().map(|(word, _)| word));
            gone.push(old);
        }
        let ours = new.clone().zip(&words).zip(&pairs.old);
        let ours = ours.filter(|((at, words), pair)| {
            let is_of_other = pair.is_some_and(|pair| !deleted[old.start + pair])
                && !gone.iter().any(|gone| words.likeness(gone).is_some());
            let mut all = words.all.iter();
            let is_like = is_unclear || all.any(|(word, _)| told.contains(word));
            !is_of_other && is_like && !is_quiet(self.ours[*at])
        });
        Some(ours.map(|((at, _), _)| at).collect())
    }
}

/// The names and numbers of a line, but none of a very long one.
struct Words<'a> {
    first: Option<&'a [u8]>,
    all: Counts<'a>,
    count: usize,
}

impl<'a> Words<'a> {
    fn of(line: &'a [u8]) -> Self {
        let mut words = match line.len() {
            ..=LONGEST => tokens(line),
            _ => Vec::new(),
        };
        words.retain(|word| word[0].is_ascii_alphanumeric() || word[0] == b'_' || !word.is_ascii());
        Self {
            first: words.first().copied(),
            count: words.len(),
            all: Counts::of(words),
        }
    }

    /// How much of both lines is the same, in thousandths, if this one can be a new
    /// version of `old`: it begins with the same word, and half of the words of the
    /// longer one are in both.
    fn likeness(&self, old: &Self) -> Option<usize> {
        let shared = old.all.iter();
        let shared = shared.map(|(word, count)| count.min(self.all.get(word)));
        let shared: usize = shared.sum();
        let is_version = self.first.is_some() && self.first == old.first;
        let longer = self.count.max(old.count);
        let is_version = is_version && shared * 2 >= longer;
        is_version.then(|| shared * 1000 / longer)
    }
}

/// Which new line is which old one. More than half of the words have to be the same,
/// since many lines begin with the same word, such as `self`. Both have to be most
/// like each other, and no other one may be as much like it.
fn pairs(old: &[&[u8]], new: &[&[u8]], until: Instant) -> Option<Alignment> {
    let mut pairs = Alignment {
        new: vec![None; old.len()],
        old: vec![None; new.len()],
    };
    if old.len().saturating_mul(new.len()) > MOST_PAIRS {
        return Some(pairs);
    }
    let [old, new] = [old, new].map(|all| {
        let all = all.iter().map(|line| Words::of(line));
        all.collect::<Vec<_>>()
    });
    let mut best_old = vec![Best::default(); old.len()];
    let mut best_new = vec![Best::default(); new.len()];
    for (at, old) in old.iter().enumerate() {
        for (other, new) in new.iter().enumerate() {
            if Instant::now() >= until {
                return None;
            }
            if let Some(likeness) = new.likeness(old).filter(|likeness| *likeness > 500) {
                best_old[at].add(other, likeness);
                best_new[other].add(at, likeness);
            }
        }
    }
    for (at, best) in best_old.iter().enumerate() {
        let new = best.at.filter(|new| best_new[*new].at == Some(at));
        if let Some(new) = new {
            pairs.new[at] = Some(new);
            pairs.old[new] = Some(at);
        }
    }
    Some(pairs)
}

/// The same, but nothing that can be a new version of an old line is left out, such as
/// that of two equal ones. These are each other's in their order.
pub(super) fn all_pairs(old: &[&[u8]], new: &[&[u8]], until: Instant) -> Option<Alignment> {
    let mut pairs = pairs(old, new, until)?;
    if old.len().saturating_mul(new.len()) > MOST_PAIRS {
        return Some(pairs);
    }
    let words: Vec<Words<'_>> = old.iter().map(|line| Words::of(line)).collect();
    for (at, line) in new.iter().enumerate() {
        if Instant::now() >= until {
            return None;
        }
        if pairs.old[at].is_some() {
            continue;
        }
        let new = Words::of(line);
        let is_left = |old: &usize| pairs.new[*old].is_none();
        let mut old = (0..words.len()).filter(is_left);
        if let Some(old) = old.find(|old| new.likeness(&words[*old]).is_some()) {
            pairs.new[old] = Some(at);
            pairs.old[at] = Some(old);
        }
    }
    Some(pairs)
}

#[derive(Clone, Default)]
struct Best {
    likeness: usize,
    /// `None` if there are two.
    at: Option<usize>,
}

impl Best {
    fn add(&mut self, at: usize, likeness: usize) {
        if likeness > self.likeness {
            *self = Self {
                likeness,
                at: Some(at),
            };
        } else if likeness == self.likeness {
            self.at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::hunks::lines;
    use super::super::text_lines::aligned;
    use super::*;

    /// Our versions of deleted lines, with `|` between the lines.
    fn versions([base, main, ours]: [&str; 3], until: Instant) -> Option<String> {
        let texts = [base, main, ours].map(|text| text.replace('|', "\n"));
        let [base, main, ours] = [0, 1, 2].map(|at| lines(texts[at].as_bytes()));
        let soon = Instant::now() + Duration::from_secs(60);
        let gaps = |new| aligned(&base, new, soon).expect("in time").gaps();
        let sides = Sides {
            base: &base,
            main: &main,
            ours: &ours,
            by_main: &gaps(&main),
            by_us: &gaps(&ours),
        };
        let all = sides.of_deleted(until)?.into_iter();
        let all = all.flat_map(|one| one.ours).map(|at| ours[at]);
        Some(String::from_utf8(all.collect::<Vec<_>>().join(&b'|')).expect("text"))
    }

    #[test]
    fn our_versions_of_deleted_lines_are_found_by_their_words() {
        let soon = Instant::now() + Duration::from_secs(60);
        for (texts, found) in [
            (["a()", "", "a(o)"], "a(o)"),
            (["a()|c = 3", "c = 30", "a(o)|c = 3"], "a(o)"),
            (["c = 3|a()", "c = 30", "c = 3|a(o)"], "a(o)"),
            (["a()|c = 3", "c = 30|d = 4", "a(o)|c = 3"], "a(o)"),
            // The other line is in our change too.
            (["a()|c(x) = 3", "c(x) = 30", "a(o)|c(x) = 5"], "a(o)"),
            (["a()|c = 3", "c = 30", "a(o)|c = 5"], "a(o)|c = 5"),
            // What we have added has none of its words.
            (["a()", "", "a(o)|log(x)|}"], "a(o)"),
            (["a(1, 2)", "", "a(1)|a(2)"], "a(1)|a(2)"),
            (["a(u)|c(x) = u", "c(x) = 3", "a(o)|c(x) = u + 5"], "a(o)"),
            // Nobody can tell which line is the new version.
            (["a()", "", "b(o)|log(x)"], "b(o)|log(x)"),
            (["a()", "", "b(o)|log(a)|}"], "b(o)|log(a)"),
            (["a(1, 2, 3)", "", "a(o)|b(x)"], "a(o)|b(x)"),
            // One shared word doesn't make it the same line, also if we have changed
            // that one more.
            (
                ["s.a()|s.n = 1 2 3 4", "s.n = 5 6", "s.a(o)|s.n = 1 2 3 4"],
                "s.a(o)",
            ),
            (
                ["ret x|ret a + b + c", "ret d(e)", "ret x + 1|ret a + b + c"],
                "ret x + 1",
            ),
            (["s.a()|b = 3", "s.c()", "s.a(o)|b = 3"], "s.a(o)"),
            // Nor does it make it the new version.
            (["s.a()", "", "s.n = 5 6 7|b(o)"], "s.n = 5 6 7|b(o)"),
            // Our version is more like the other old line.
            (["s.a()|s.u = 3", "s.u = 30", "s.a(u, 3)"], "s.a(u, 3)"),
            // Or which one is gone.
            (["a(1)|a(2)", "a(3)", "a(1)|a(o)"], "a(o)"),
            (["a(1)|a(2)", "a(3)", "a(o)|a(2)"], "a(o)"),
            // Main has changed or moved it.
            (["a()", "b()", "a(o)"], ""),
            (["a(x, 1)|c = 3", "a(x, 2)|c = 4", "a(x, o)|c = 3"], ""),
            (["a()|b|c", "b|c|a()", "a(o)|b|c"], ""),
            // We have not changed it.
            (["a()|c(x) = 3", "c(x) = 30", "a()|c(x) = 5"], ""),
            // A bracket alone says nothing.
            (["}|c = 3", "c = 30", "} o|c = 3"], ""),
        ] {
            assert_eq!(versions(texts, soon).as_deref(), Some(found), "{texts:?}");
        }
        assert_eq!(versions(["a()", "", "a(o)"], Instant::now()), None);
        // A long line isn't compared, so nobody can tell.
        let long = format!("a({})", "x".repeat(LONGEST));
        let found = versions([&long, "", "a(o)|log(b)"], soon);
        assert_eq!(found.as_deref(), Some("a(o)|log(b)"));
    }
}
