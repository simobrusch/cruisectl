//! Which markers are new, and which ones are gone.

use std::collections::{HashMap, HashSet, VecDeque};

use super::WeakKind;
use super::collector::text_number;
use super::groups::{Group, TOP};
use super::names::declared;
use super::ranges::{Ranges, is_wide};
use super::reading::{ALL_RULES, About, Effect, Mark};
use super::work;

/// How many old markers a new one is compared with to find a similar place.
const MAX_COMPARED: usize = 32;

/// Words that say nothing about which place in the code it is.
const COMMON: &str = "\
    abstract async await class const def default else enum export final fn for from func \
    function if impl import interface let mod mut private protected pub public return self \
    static struct this type var";

/// A marker and where it is.
pub(super) struct Placed<'a> {
    pub file: usize,
    pub mark: &'a Mark,
    /// What it is about. A renamed test has its old name here.
    pub about: About,
    /// The group around it, by its old name too.
    pub group: Group,
}

type Key<'a> = (usize, WeakKind, &'a str, &'a str, &'a About, Group, bool);

impl Placed<'_> {
    /// Markers with the same key are one. Those that come from another file
    /// are found by their code instead.
    fn key(&self) -> Key<'_> {
        let Mark { kind, tool, .. } = self.mark;
        let rule = rule_of(self.mark);
        let is_unsure = self.mark.effect == Effect::Unsure;
        let (about, group) = (&self.about, self.group());
        (self.file, *kind, tool, rule, about, group, is_unsure)
    }

    /// An exemption can move within its file. A skip belongs to one test, and
    /// another group can have a test with the same name.
    pub(super) fn group(&self) -> Group {
        match self.mark.kind {
            WeakKind::LintOff | WeakKind::CoverageOut => TOP,
            _ => self.group,
        }
    }
}

/// `eslint-plugin/some-rule` stays the same rule when its plugin gets another
/// name.
pub(super) fn rule_of(mark: &Mark) -> &str {
    match mark.kind {
        WeakKind::LintOff => mark.rule.rsplit('/').next().unwrap_or(&mark.rule),
        _ => &mark.rule,
    }
}

/// The markers in `new` that have no counterpart in `old`, as indexes. To find
/// out what is gone, swap the two.
pub(super) fn only_in(new: &[Placed], old: &[Placed]) -> Vec<usize> {
    left_of((0..new.len()).collect(), new, old, |left| left)
}

/// The same for markers that have a reach.
pub(super) fn reaching_more<'a>(
    new: &'a [Placed<'a>],
    old: &'a [Placed<'a>],
    ranges: &Ranges<'a>,
) -> Vec<usize> {
    let narrow = (0..new.len()).filter(|&i| !is_wide(&new[i])).collect();
    let mut left = left_of(narrow, new, old, |left| {
        left.into_iter()
            .filter(|&i| !ranges.covers(&new[i]))
            .collect()
    });
    left.extend(ranges.wider(new, old));
    left.sort_unstable();
    left
}

fn left_of(
    left: Vec<usize>,
    new: &[Placed],
    old: &[Placed],
    without_reached: impl Fn(Vec<usize>) -> Vec<usize>,
) -> Vec<usize> {
    let mut is_used = vec![false; old.len()];
    let left = without_same(left, new, old, &mut is_used);
    let left = without_reached(without_covered(left, new, old));
    without_similar(left, new, old, &mut is_used)
}

fn without_same(
    left: Vec<usize>,
    new: &[Placed],
    old: &[Placed],
    is_used: &mut [bool],
) -> Vec<usize> {
    let mut free: HashMap<Key, VecDeque<usize>> = HashMap::new();
    for (i, mark) in old.iter().enumerate() {
        free.entry(mark.key()).or_default().push_back(i);
    }
    left.into_iter()
        .filter(|&i| {
            let same = free.get_mut(&new[i].key()).and_then(|queue| {
                let first = *queue.front()?;
                // `ignore next 9` covers more than `ignore next 2`.
                let is_enough = old[first].mark.size >= new[i].mark.size;
                is_enough.then(|| queue.pop_front()).flatten()
            });
            if let Some(same) = same {
                is_used[same] = true;
            }
            same.is_none()
        })
        .collect()
}

/// An old marker for all rules covers a new one for one rule at the same place.
fn without_covered(left: Vec<usize>, new: &[Placed], old: &[Placed]) -> Vec<usize> {
    let for_all: HashSet<Key> = old
        .iter()
        .filter(|it| &*it.mark.rule == ALL_RULES)
        .map(Placed::key)
        .collect();
    let is_covered = |it: &Placed| {
        let (file, kind, tool, rule, about, group, is_unsure) = it.key();
        // The same marker once more is no part of the old one.
        rule != ALL_RULES
            && for_all.contains(&(file, kind, tool, ALL_RULES, about, group, is_unsure))
    };
    left.into_iter().filter(|&i| !is_covered(&new[i])).collect()
}

/// The line that a marker is about may have changed a little.
fn without_similar(
    left: Vec<usize>,
    new: &[Placed],
    old: &[Placed],
    is_used: &mut [bool],
) -> Vec<usize> {
    type Place<'a> = (usize, WeakKind, &'a str, &'a str, &'a str, Group);
    fn place_of<'a>(it: &'a Placed) -> Option<Place<'a>> {
        let About::Code(place) = &it.about else {
            return None;
        };
        let first = || words(&place.words).find(|word| COMMON.split(' ').all(|it| it != *word));
        let name = declared(&place.words).or_else(first)?;
        let Mark {
            kind, tool, rule, ..
        } = it.mark;
        Some((it.file, *kind, tool, rule, name, it.group()))
    }
    if left.is_empty() {
        return left;
    }
    let mut free: HashMap<Place, Vec<(usize, Vec<u64>)>> = HashMap::new();
    for (i, mark) in old.iter().enumerate() {
        if !is_used[i]
            && let Some(place) = place_of(mark)
        {
            let numbers = numbers(&mark.about);
            free.entry(place).or_default().push((i, numbers));
        }
    }
    left.into_iter()
        .filter(|&i| {
            let Some(others) = place_of(&new[i]).and_then(|place| free.get_mut(&place)) else {
                return true;
            };
            let numbers = numbers(&new[i].about);
            let similar = others
                .iter()
                .take(MAX_COMPARED)
                .position(|(other, others)| {
                    old[*other].mark.size >= new[i].mark.size && are_similar(&numbers, others)
                });
            if let Some(at) = similar {
                is_used[others.remove(at).0] = true;
            }
            similar.is_none()
        })
        .collect()
}

/// Whether they have at least half of their words in common, or one has all of
/// the other: a new format can break a line in two.
fn are_similar(a: &[u64], b: &[u64]) -> bool {
    work::add(a.len() + b.len());
    let common = a
        .iter()
        .filter(|word| b.binary_search(word).is_ok())
        .count();
    let is_part = common >= 2 && common == a.len().min(b.len());
    is_part || 2 * common >= a.len() + b.len() - common
}

/// A number for each word of a place, sorted, each once.
fn numbers(about: &About) -> Vec<u64> {
    let About::Code(code) = about else {
        return Vec::new();
    };
    let mut numbers: Vec<u64> = words(&code.words).map(text_number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

fn words(place: &str) -> impl Iterator<Item = &str> {
    place
        .split_whitespace()
        .filter(|word| word.contains(|c: char| c.is_alphanumeric() || c == '_'))
}
