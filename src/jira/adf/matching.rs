//! Finds which block of the edited text is which block of the original.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

use super::align::{align, between};

/// For each block of the edited text, the block of the original.
pub(super) struct Matches {
    /// The same block, untouched.
    pub same: Vec<Option<usize>>,
    /// The part of `same` that is still in its old order.
    in_order: Vec<Option<usize>>,
    /// Whether each block of the original has no match.
    left: Vec<bool>,
}

impl Matches {
    /// A block is untouched if its Markdown is, letter for letter, that of an
    /// original block. Of several equal ones, it is the one at its place:
    ///
    /// 1. in the order of the original, with the common start and end first;
    /// 2. the same without looking at spaces and tabs at line ends, because
    ///    many editors strip them;
    /// 3. anywhere, for blocks that were moved.
    ///
    /// Each original is found once, so the copy of a doubled block is new, and
    /// a removed block is simply not found. What isn't found is written anew
    /// from its Markdown.
    pub fn new(old: &[&str], new: &[&str]) -> Self {
        let in_order = align(old, new);
        let mut found = Self {
            same: in_order.clone(),
            in_order,
            left: vec![true; old.len()],
        };
        for at in found.in_order.iter().flatten() {
            found.left[*at] = false;
        }
        if found.is_complete() {
            return found;
        }
        let stripped = |texts: &[&str]| texts.iter().map(|text| strip(text)).collect::<Vec<_>>();
        let (old_stripped, new_stripped) = (stripped(old), stripped(new));
        found.add_in_order(&old_stripped, &new_stripped);
        found.add_moved(old, new);
        found.add_moved(&old_stripped, &new_stripped);
        found
    }

    /// The blocks that were edited, by their place between known neighbors.
    /// `is_old` and `is_new` choose which ones can belong together. A single one
    /// that is left on both sides was edited and moved.
    pub fn edited(
        &self,
        is_old: impl Fn(usize) -> bool,
        is_new: impl Fn(usize) -> bool,
    ) -> Vec<Option<usize>> {
        let old = (0..self.left.len()).map(|at| self.left[at] && is_old(at));
        let new = (0..self.same.len()).map(|at| self.same[at].is_none() && is_new(at));
        let (mut old, mut new): (Vec<_>, Vec<_>) = (old.collect(), new.collect());
        let mut found = between(&self.in_order, &old, &new);
        for (at, pair) in found.iter().enumerate() {
            if let Some(pair) = pair {
                (old[*pair], new[at]) = (false, false);
            }
        }
        let rest = |left: &[bool]| (0..left.len()).filter(|at| left[*at]).collect::<Vec<_>>();
        if let ([old], [new]) = (rest(&old).as_slice(), rest(&new).as_slice()) {
            found[*new] = Some(*old);
        }
        found
    }

    pub fn is_left(&self, old: usize) -> bool {
        self.left[old]
    }

    fn is_complete(&self) -> bool {
        self.same.iter().all(Option::is_some) || !self.left.contains(&true)
    }

    fn take(&mut self, new: usize, old: usize) {
        self.same[new] = Some(old);
        self.left[old] = false;
    }

    fn unmatched(&self) -> Vec<usize> {
        let all = 0..self.same.len();
        all.filter(|at| self.same[*at].is_none()).collect()
    }

    fn add_in_order(&mut self, old: &[String], new: &[String]) {
        let old_at: Vec<_> = (0..old.len()).filter(|at| self.left[*at]).collect();
        let new_at = self.unmatched();
        let old: Vec<&str> = old_at.iter().map(|at| old[*at].as_str()).collect();
        let new: Vec<&str> = new_at.iter().map(|at| new[*at].as_str()).collect();
        for (new, old) in align(&old, &new).into_iter().enumerate() {
            if let Some(old) = old {
                self.take(new_at[new], old_at[old]);
                self.in_order[new_at[new]] = Some(old_at[old]);
            }
        }
    }

    fn add_moved<K: Eq + Hash>(&mut self, old: &[K], new: &[K]) {
        let mut free: HashMap<&K, VecDeque<usize>> = HashMap::new();
        for at in (0..old.len()).filter(|at| self.left[*at]) {
            free.entry(&old[at]).or_default().push_back(at);
        }
        for at in self.unmatched() {
            if let Some(old) = free.get_mut(&new[at]).and_then(VecDeque::pop_front) {
                self.take(at, old);
            }
        }
    }
}

fn strip(text: &str) -> String {
    let lines = text.split('\n');
    let lines = lines.map(|line| line.trim_end_matches([' ', '\t']));
    lines.collect::<Vec<_>>().join("\n")
}
