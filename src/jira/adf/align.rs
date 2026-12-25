//! Finds what two sequences have in common, in the same order.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// Up to this many pairs are compared one by one.
const MOST_PAIRS: usize = 1_000_000;

type Pair = (usize, usize);

/// For each new item, the old one that it is. The common start and end come
/// first, then the longest common part of what is between them. In a very long
/// text, items that exist only once divide it into shorter parts.
pub(in crate::jira) fn align<K: Copy + Eq + Hash>(old: &[K], new: &[K]) -> Vec<Option<usize>> {
    let mut found = vec![None; new.len()];
    let mut waiting = vec![(0..old.len(), 0..new.len())];
    while let Some((o, n)) = waiting.pop() {
        let start = common(old[o.clone()].iter(), new[n.clone()].iter());
        let (o, n) = (o.start + start..o.end, n.start + start..n.end);
        let end = common(old[o.clone()].iter().rev(), new[n.clone()].iter().rev());
        for at in 1..=start {
            found[n.start - at] = Some(o.start - at);
        }
        for at in 1..=end {
            found[n.end - at] = Some(o.end - at);
        }
        let (o, n) = (o.start..o.end - end, n.start..n.end - end);
        if o.is_empty() || n.is_empty() {
            continue;
        }
        let short = o.len().saturating_mul(n.len()) <= MOST_PAIRS;
        let pairs = if short {
            longest(&old[o.clone()], &new[n.clone()])
        } else {
            landmarks(&old[o.clone()], &new[n.clone()])
        };
        let straight = in_place(&old[o.clone()], &new[n.clone()]);
        let edited_in_place = !straight.is_empty() && straight.len() >= pairs.len();
        let pairs = if edited_in_place { straight } else { pairs };
        let pairs: Vec<Pair> = pairs
            .into_iter()
            .map(|(a, b)| (o.start + a, n.start + b))
            .collect();
        for (a, b) in &pairs {
            found[*b] = Some(*a);
        }
        if !short && !edited_in_place && !pairs.is_empty() {
            waiting.extend(gaps(&pairs, o, n));
        }
    }
    found
}

/// Pairs what is left over by its place: between the same two neighbors, in
/// order. `known` are the pairs of [`align`].
pub(super) fn between(
    known: &[Option<usize>],
    old_left: &[bool],
    new_left: &[bool],
) -> Vec<Option<usize>> {
    let mut found = vec![None; known.len()];
    let mut pairs: Vec<Pair> = Vec::new();
    for (new, old) in known.iter().enumerate() {
        if let Some(old) = old.filter(|old| pairs.last().is_none_or(|(last, _)| last < old)) {
            pairs.push((old, new));
        }
    }
    for (o, n) in gaps(&pairs, 0..old_left.len(), 0..new_left.len()) {
        let old = o.filter(|at| old_left[*at]);
        for (old, new) in old.zip(n.filter(|at| new_left[*at])) {
            found[new] = Some(old);
        }
    }
    found
}

fn common<'a, K: Eq + 'a>(
    old: impl Iterator<Item = &'a K>,
    new: impl Iterator<Item = &'a K>,
) -> usize {
    old.zip(new).take_while(|(a, b)| a == b).count()
}

/// The parts before, between and behind the pairs.
fn gaps(pairs: &[Pair], o: Range<usize>, n: Range<usize>) -> Vec<(Range<usize>, Range<usize>)> {
    let mut start = (o.start, n.start);
    let mut out = Vec::new();
    for (old, new) in pairs.iter().copied().chain([(o.end, n.end)]) {
        out.push((start.0..old, start.1..new));
        start = (old + 1, new + 1);
    }
    out
}

/// Equal items at the same place, if both have the same length. Of several
/// equal blocks, this finds the one that wasn't edited.
fn in_place<K: Eq>(old: &[K], new: &[K]) -> Vec<Pair> {
    if old.len() != new.len() {
        return Vec::new();
    }
    let same = (0..old.len()).filter(|at| old[*at] == new[*at]);
    same.map(|at| (at, at)).collect()
}

fn longest<K: Eq>(old: &[K], new: &[K]) -> Vec<Pair> {
    let width = new.len() + 1;
    // The length of the longest common part from each place on.
    let mut lengths = vec![0_u32; (old.len() + 1) * width];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            lengths[a * width + b] = if old[a] == new[b] {
                lengths[(a + 1) * width + b + 1] + 1
            } else {
                lengths[(a + 1) * width + b].max(lengths[a * width + b + 1])
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    let mut pairs = Vec::new();
    while a < old.len() && b < new.len() {
        if old[a] == new[b] {
            pairs.push((a, b));
            (a, b) = (a + 1, b + 1);
        } else if lengths[(a + 1) * width + b] >= lengths[a * width + b + 1] {
            a += 1;
        } else {
            b += 1;
        }
    }
    pairs
}

/// The longest rising row of items that both sides have exactly once.
fn landmarks<K: Copy + Eq + Hash>(old: &[K], new: &[K]) -> Vec<Pair> {
    let (once_old, once_new) = (once(old), once(new));
    let mut pairs: Vec<Pair> = once_new
        .iter()
        .filter_map(|(item, new)| Some((*once_old.get(item)?, *new)))
        .collect();
    pairs.sort_unstable_by_key(|(_, new)| *new);
    // For each length, the pair that ends such a row lowest.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![None; pairs.len()];
    for (at, (old, _)) in pairs.iter().enumerate() {
        let length = ends.partition_point(|end| pairs[*end].0 < *old);
        before[at] = length.checked_sub(1).map(|length| ends[length]);
        if length == ends.len() {
            ends.push(at);
        } else {
            ends[length] = at;
        }
    }
    let mut row = Vec::new();
    let mut next = ends.last().copied();
    while let Some(at) = next {
        row.push(pairs[at]);
        next = before[at];
    }
    row.reverse();
    row
}

/// The items that exist exactly once, with their place.
fn once<K: Copy + Eq + Hash>(items: &[K]) -> HashMap<K, usize> {
    let mut places: HashMap<K, Option<usize>> = HashMap::new();
    for (at, item) in items.iter().enumerate() {
        let place = places.entry(*item).or_insert(Some(at));
        *place = place.filter(|first| *first == at);
    }
    let found = places.into_iter();
    found.filter_map(|(item, at)| Some((item, at?))).collect()
}

#[cfg(test)]
#[path = "align_tests.rs"]
mod tests;
