//! What the lists of GitHub lack, and whose turn it is to be asked for by name.

use std::collections::{HashMap, HashSet};

use jiff::{SignedDuration, Timestamp};

use crate::domain::{Pr, PrId, Run};
use crate::ports::{GitHubData, GitHubFetched, GitHubItem, GitHubPart, RunId};

/// Each of them costs a request of its own.
const MOST_ASKED: usize = 20;
/// Pull requests have so many of them, and runs that failed too, as long as there
/// are any.
const OWN_PLACES: usize = 5;
/// What was read so shortly ago is new enough. It only holds for lists that are
/// cut: something that left a whole one has changed.
const FRESH: SignedDuration = SignedDuration::from_mins(1);
/// The same for runs that have failed. There can be a hundred of them, and only
/// somebody who starts one again on GitHub changes it.
const FRESH_FAILURE: SignedDuration = SignedDuration::from_mins(10);
/// So long after our own change, GitHub may still tell how something was before it.
const UNSETTLED: SignedDuration = SignedDuration::from_mins(10);

/// After so many answers without a word about it, GitHub won't tell.
const MOST_MISSES: u32 = 5;

/// Those that go first are asked for first, if they wait equally long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// A run that is not over, or waits for somebody.
    OpenRun,
    Pr,
    /// A run that somebody can start again.
    EndedRun,
}

struct Lacking {
    item: GitHubItem,
    rank: Rank,
    is_cut: bool,
}

struct Wanted {
    item: GitHubItem,
    /// How many answers said nothing about it, though they were asked.
    misses: u32,
    /// Whether the last fetch asked for it. The answer to an older one can be from
    /// before the change.
    is_asked: bool,
}

#[derive(Default)]
pub struct Names {
    /// What nobody knows about, because the last lists lack it.
    lacking: Vec<Lacking>,
    /// What we changed since it was last read.
    wanted: Vec<Wanted>,
    /// In which fetch each of them was last asked for.
    asked: HashMap<GitHubItem, u64>,
    /// When GitHub last told about it.
    read: HashMap<GitHubItem, Timestamp>,
    /// When the first fetch after our own change went out.
    changed: HashMap<GitHubItem, Timestamp>,
    /// The number of the last fetch.
    number: u64,
}

impl Names {
    pub fn want(&mut self, item: GitHubItem) {
        self.wanted.retain(|known| known.item != item);
        self.wanted.push(Wanted {
            item,
            misses: 0,
            is_asked: false,
        });
    }

    /// What the next fetch asks for by name: what we changed, and then the others,
    /// those first that waited longest.
    pub fn next(&mut self, now: Timestamp) -> (Vec<PrId>, Vec<RunId>) {
        for wanted in &mut self.wanted {
            wanted.is_asked = true;
        }
        self.changed.retain(|_, at| is_within(*at, now, UNSETTLED));
        let new = self.wanted.iter().filter(|wanted| wanted.misses == 0);
        let new = new.map(|wanted| (wanted.item.clone(), now));
        self.changed.extend(new);
        let wanted = self.wanted.iter().map(|wanted| wanted.item.clone());
        let mut turn: Vec<_> = wanted.collect();
        let mut others = self.turn(now);
        others.retain(|item| !turn.contains(item));
        turn.extend(others);
        self.number += 1;
        let asked = turn.iter().map(|item| (item.clone(), self.number));
        self.asked.extend(asked);
        split(turn)
    }

    /// Those that waited longest, but with places for each kind, so that many of
    /// one never keep out the others.
    fn turn(&self, now: Timestamp) -> Vec<GitHubItem> {
        let lacking = self.lacking.iter();
        let mut due: Vec<&Lacking> = lacking.filter(|x| self.is_due(x, now)).collect();
        due.sort_by_key(|x| (self.asked.get(&x.item).copied(), x.rank));
        let first_of = |rank| due.iter().filter(move |x| x.rank == rank).take(OWN_PLACES);
        let held = first_of(Rank::Pr).chain(first_of(Rank::EndedRun));
        let held: HashSet<&GitHubItem> = held.map(|x| &x.item).collect();
        let others = due.iter().filter(|x| !held.contains(&x.item));
        let others = others.take(MOST_ASKED - held.len()).map(|x| &x.item);
        let others: HashSet<&GitHubItem> = others.collect();
        let items = due.iter().map(|x| &x.item);
        let turn = items.filter(|item| held.contains(item) || others.contains(item));
        turn.cloned().collect()
    }

    fn is_due(&self, lacking: &Lacking, now: Timestamp) -> bool {
        let is_settled = !self.changed.contains_key(&lacking.item);
        let fresh = match lacking.rank {
            Rank::EndedRun if is_settled => FRESH_FAILURE,
            _ => FRESH,
        };
        let is_fresh = |at: &Timestamp| is_within(*at, now, fresh);
        !(lacking.is_cut && self.read.get(&lacking.item).is_some_and(is_fresh))
    }

    /// Takes note of an answer with data. `known` is all that is known with it.
    pub fn take(
        &mut self,
        fetched: &GitHubFetched,
        new: &GitHubData,
        known: &GitHubData,
        now: Timestamp,
    ) {
        let read: HashSet<GitHubItem> = items(new).collect();
        let prs = known.prs.iter().filter_map(|pr| lacking_pr(pr, fetched));
        let runs = known.runs.iter();
        let runs = runs.filter_map(|run| lacking_run(run, fetched));
        let lacking = prs.chain(runs).filter(|x| !read.contains(&x.item));
        self.lacking = lacking.collect();
        let is_known = |item: &GitHubItem| read.contains(item) || fetched.gone.contains(item);
        self.wanted.retain_mut(|x| {
            x.misses += u32::from(x.is_asked);
            !x.is_asked || !(is_known(&x.item) || x.misses >= MOST_MISSES)
        });
        self.read.extend(read.into_iter().map(|item| (item, now)));
        let known: HashSet<GitHubItem> = items(known).collect();
        self.read.retain(|item, _| known.contains(item));
        self.asked.retain(|item, _| known.contains(item));
    }

    /// Nothing changed, also not with those that were asked for.
    pub fn unchanged(&mut self, asked: impl Iterator<Item = GitHubItem>, now: Timestamp) {
        self.wanted.retain(|wanted| !wanted.is_asked);
        self.read.extend(asked.map(|item| (item, now)));
    }

    pub fn forget(&mut self, gone: &[GitHubItem]) {
        self.lacking.retain(|x| !gone.contains(&x.item));
        self.read.retain(|item, _| !gone.contains(item));
        self.asked.retain(|item, _| !gone.contains(item));
    }
}

fn is_within(at: Timestamp, now: Timestamp, time: SignedDuration) -> bool {
    now.duration_since(at).abs() < time
}

fn split(items: Vec<GitHubItem>) -> (Vec<PrId>, Vec<RunId>) {
    let (mut prs, mut runs) = (Vec::new(), Vec::new());
    for item in items {
        match item {
            GitHubItem::Pr(id) => prs.push(id),
            GitHubItem::Run(id) => runs.push(id),
        }
    }
    (prs, runs)
}

fn items(data: &GitHubData) -> impl Iterator<Item = GitHubItem> {
    let prs = data.prs.iter().map(|pr| GitHubItem::Pr(pr.id.clone()));
    prs.chain(data.runs.iter().map(|run| GitHubItem::Run(name(run))))
}

pub fn name(run: &Run) -> RunId {
    RunId {
        repo: run.repo.clone(),
        id: run.id,
    }
}

/// Only one that was open can have changed. A list that could not be read says
/// nothing about it.
fn lacking_pr(pr: &Pr, fetched: &GitHubFetched) -> Option<Lacking> {
    let part = GitHubPart::Prs(pr.id.repo.clone());
    let is_lacking = pr.is_open() && !fetched.missing.contains(&part);
    is_lacking.then(|| Lacking {
        item: GitHubItem::Pr(pr.id.clone()),
        rank: Rank::Pr,
        is_cut: fetched.cut.contains(&part),
    })
}

/// A run stays where it was in the list, whatever happens to it. So one that is
/// not over, or can be started again, has to be asked for.
fn lacking_run(run: &Run, fetched: &GitHubFetched) -> Option<Lacking> {
    let part = GitHubPart::Runs(run.repo.clone());
    let rank = match run.state {
        state if state.may_go_on() => Rank::OpenRun,
        state if state.has_failed() => Rank::EndedRun,
        _ => return None,
    };
    let is_lacking = !fetched.missing.contains(&part) && fetched.cut.contains(&part);
    is_lacking.then(|| Lacking {
        item: GitHubItem::Run(name(run)),
        rank,
        is_cut: true,
    })
}
