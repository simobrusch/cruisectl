//! Compares the assertions of a test before and after: which are gone, and
//! whether as many others are new that ask for as much.

use std::collections::{HashMap, HashSet, VecDeque};

use super::checks::Check;
use super::strength::Asks;
use super::work;

/// The assertions that only one side has.
#[derive(Default)]
pub(super) struct Diff<'a> {
    pub lost: Vec<&'a Check>,
    pub came: Vec<&'a Check>,
    /// Whether one that stays may not run now, or fail unseen.
    pub has_doubts: bool,
}

/// What a test no longer checks.
#[derive(Default)]
pub(super) struct Loss<'a> {
    pub gone: Vec<&'a Check>,
    /// What asks for less in the place of some of them.
    pub weaker: Vec<&'a Check>,
    /// How many have another one in their place, and nobody knows whether that
    /// is as strict.
    pub other: usize,
}

impl<'a> Diff<'a> {
    pub(super) fn of(old: &'a [Check], new: &'a [Check]) -> Self {
        work::add(old.len() + new.len());
        let mut free: HashMap<u32, VecDeque<&Check>> = HashMap::new();
        for check in new {
            free.entry(check.number).or_default().push_back(check);
        }
        let mut diff = Self::default();
        let mut kept = HashSet::new();
        for check in old {
            let same = free.get_mut(&check.number).and_then(VecDeque::pop_front);
            match same {
                Some(same) => {
                    diff.has_doubts |= same.doubts > check.doubts;
                    kept.insert(same.at);
                }
                None => diff.lost.push(check),
            }
        }
        diff.came = new.iter().filter(|it| !kept.contains(&it.at)).collect();
        diff
    }

    /// What is gone, and what is only another assertion now. A new one counts
    /// wherever it stands in the test.
    pub(super) fn judge(&self) -> Loss<'a> {
        let is_little = |check: &&Check| check.asks == Asks::Little;
        let (little, mut much): (Vec<_>, Vec<_>) = self.lost.iter().copied().partition(is_little);
        let values: HashSet<u32> = values(&much);
        // `assert a() == 1` became `assert a()`.
        let asks_less = |check: &&Check| {
            is_little(check)
                || check.asks == Asks::Truth && check.values.iter().any(|it| values.contains(it))
        };
        let (weak, strong): (Vec<_>, Vec<_>) = self.came.iter().copied().partition(asks_less);
        let short = much.len().saturating_sub(strong.len());
        let about = self::values(&strong);
        let is_known = |check: &&Check| check.values.iter().any(|it| about.contains(it));
        // Those with the same value have another one now, so the others are gone.
        much.sort_by_key(|check| is_known(check));
        let left = (strong.len() + weak.len()).saturating_sub(much.len());
        // To ask what a value is says more than to ask whether there is one.
        let vague = little.iter().take(left).filter(|check| !is_known(check));
        Loss {
            other: much.len() - short + vague.count(),
            gone: much[..short]
                .iter()
                .chain(little.iter().skip(left))
                .copied()
                .collect(),
            weaker: weak.into_iter().take(short).collect(),
        }
    }
}

fn values(checks: &[&Check]) -> HashSet<u32> {
    checks.iter().flat_map(|it| it.values.clone()).collect()
}
