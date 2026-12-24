//! Our own changes of the last minutes. Jira's lists can lag behind them.
//!
//! What the board shows and what a change relies on are two things. The board
//! may show our order until a list knows it. A change is only made if the list,
//! just as Jira sent it, has the story where we can explain it. An old place of
//! our own for a moment, or a change refused too often, are allowed mistakes. To
//! overwrite what someone else did is none.
//!
//! This is only in memory. After a restart, the board shows what Jira's lists
//! say.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::clock::Moment;
use crate::domain::{IssueId, Spot, Story, StoryKey, ranked};
use crate::ports::Place;

/// How long a list may lag.
const LAG: Duration = Duration::from_secs(2 * 60);
/// How long the board shows our order although no list knows it.
const SHOWN: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Own(Mutex<Changes>);

#[derive(Default)]
struct Changes {
    /// The stories that we changed, or may have changed, the latest last.
    stories: Vec<(IssueId, Moment)>,
    /// Changes of an order that no list has shown yet, the latest last.
    open: Vec<(Reordered, Moment)>,
    /// The stories of changes that a list has shown, but not on the board yet.
    unshown: Vec<(StoryKey, Option<u64>)>,
    /// Where stories were when we took them to another list.
    left: Vec<(StoryKey, Spot, Moment)>,
}

/// Stories that got a place in a sprint or in the backlog.
#[derive(Clone, Debug)]
pub(super) struct Reordered {
    pub sprint: Option<u64>,
    pub keys: Vec<StoryKey>,
    /// Without one, Jira left them where they were.
    pub place: Option<Place>,
    /// The order of the list before, as we knew it.
    pub before: Vec<StoryKey>,
}

/// For a story whose place we can't explain.
pub(super) fn not_yet(key: &StoryKey) -> String {
    format!("Jira's lists don't agree about {key} yet. Try again in a moment.")
}

/// Whether a story is where it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Explained {
    Yes,
    /// Someone else moved it.
    No,
    /// Someone else moved it, or the list lags in a way that we don't know.
    Unsure,
}

impl Own {
    pub fn forget(&self) {
        *self.lock() = Changes::default();
    }

    /// Call this when Jira gets a change, since one without an answer may have
    /// been made as well. It says nothing about the order.
    pub fn note(&self, ids: &[IssueId], at: Moment) {
        let mut all = self.lock();
        all.stories.retain(|(id, _)| !ids.contains(id));
        all.stories.extend(ids.iter().map(|id| (id.clone(), at)));
    }

    /// Jira brought these stories into a list, or may have. The change tells
    /// which of them have a new place there.
    pub fn note_order(&self, moved: &[StoryKey], change: Reordered, at: Moment) {
        let mut all = self.lock();
        let all = &mut *all;
        for (other, _) in &mut all.open {
            if other.sprint != change.sprint {
                all.left
                    .extend(other.forget(moved).map(|(key, spot)| (key, spot, at)));
            }
        }
        all.open.push((change, at));
        let has_place = |x: &Reordered| x.place.is_some() && !x.keys.is_empty();
        all.open.retain(|(change, _)| has_place(change));
    }

    /// We take this story to another list. In `list` it had a place that we can
    /// explain.
    pub fn note_left(&self, key: &StoryKey, list: &[Story], at: Moment) {
        let spot = Spot::of(list, key).map(|spot| (key.clone(), spot, at));
        self.lock().left.extend(spot);
    }

    /// Whether we took this story out of that list, and no list has shown it
    /// yet. If that list still has it, this is no one else's change.
    pub fn has_left(&self, key: &StoryKey, sprint: Option<u64>, now: Moment) -> bool {
        let all = self.lock();
        let mut left = all.left.iter();
        left.any(|(other, spot, at)| other == key && spot.sprint == sprint && now.since(*at) < LAG)
    }

    /// The stories that the lists may not know well, the latest first.
    pub fn ids(&self, now: Moment) -> Vec<IssueId> {
        let all = self.lock();
        let recent = all.stories.iter().rev();
        let recent = recent.filter(|(_, at)| now.since(*at) < LAG);
        recent.map(|(id, _)| id.clone()).collect()
    }

    /// Whether a change may rely on the place of this story. The list has to be
    /// as Jira sent it, and `expected` is where the user saw the story.
    pub fn explain(
        &self,
        key: &StoryKey,
        expected: &Spot,
        list: &[Story],
        now: Moment,
    ) -> Explained {
        let Some(spot) = Spot::of(list, key) else {
            return Explained::No;
        };
        let all = self.lock();
        let open = all
            .open
            .iter()
            .filter(|(change, at)| change.sprint == spot.sprint && now.since(*at) < LAG);
        let open: Vec<&Reordered> = open.map(|(change, _)| change).collect();
        let is_open = |key: &StoryKey| {
            let mut unshown = all.unshown.iter();
            open.iter().any(|change| change.keys.contains(key))
                || unshown.any(|(other, sprint)| other == key && *sprint == spot.sprint)
        };
        // A neighbor that we moved can have come along with the story.
        let is_same = |place: &Spot| {
            let same = |one: &Option<StoryKey>, other: &Option<StoryKey>| {
                one == other && !one.as_ref().is_some_and(is_open)
            };
            let is_beside = same(&place.previous, &spot.previous) || same(&place.next, &spot.next);
            *place == spot || (place.sprint == spot.sprint && is_beside)
        };
        if is_same(expected) {
            return Explained::Yes;
        }
        let mut left = all
            .left
            .iter()
            .filter(|(other, _, at)| other == key && now.since(*at) < LAG);
        let Some(last) = open.iter().rposition(|change| change.keys.contains(key)) else {
            // If we moved a story beside it, the list may only lack that.
            let mut beside = [
                &expected.previous,
                &expected.next,
                &spot.previous,
                &spot.next,
            ]
            .into_iter()
            .flatten();
            let is_unsure = beside.any(is_open) || left.next().is_some();
            return if is_unsure {
                Explained::Unsure
            } else {
                Explained::No
            };
        };
        // Where our last change put it. A later one of another story can give it
        // a new neighbor, but only if it still knew the story there.
        let mut ours = open[last].spot_in(&open[last].after(), key);
        let mut is_ours = ours.as_ref().is_some_and(is_same);
        for change in &open[last + 1..] {
            if change.spot_in(&change.before, key) == ours {
                ours = change.spot_in(&change.after(), key);
                is_ours |= ours.as_ref().is_some_and(is_same);
            }
        }
        // If the list still has a neighbor that we took away, it is older than
        // that, or Jira never took it. Then our place counts only if the two are
        // as they were.
        let was_beside = |other: &Option<StoryKey>, side: fn(&Spot) -> &Option<StoryKey>| {
            let mut gone = all.left.iter().filter(|(gone, was, at)| {
                Some(gone) == other.as_ref() && was.sprint == spot.sprint && now.since(*at) < LAG
            });
            gone.all(|(_, was, _)| side(was).as_ref() == Some(key))
        };
        let is_ours = is_ours
            && was_beside(&spot.previous, |was| &was.next)
            && was_beside(&spot.next, |was| &was.previous);
        // Where it was before our changes. If someone else puts it back exactly there
        // before any list has shown our change, that looks like a lag. Nobody
        // can tell, so their change is lost then.
        let is_old =
            |change: &&Reordered| change.spot_in(&change.before, key) == Some(spot.clone());
        let has_left = left.any(|(_, was, _)| *was == spot);
        if is_ours || has_left || open[..=last].iter().any(is_old) {
            Explained::Yes
        } else {
            Explained::Unsure
        }
    }

    /// The stories as the board shows them: in our order, as long as no list knows
    /// it. If one does, that change and those before it are over for good.
    pub fn arrange(&self, stories: Vec<Story>, now: Moment) -> Vec<Story> {
        self.lock().arrange(stories, &[], now)
    }

    /// The same, but this goes to the board. These lists couldn't be read. Their
    /// old stories stay as they are, since they tell nothing about our changes.
    pub fn arrange_read(
        &self,
        stories: Vec<Story>,
        unread: &[Option<u64>],
        now: Moment,
    ) -> Vec<Story> {
        let mut all = self.lock();
        let shown = all.arrange(stories, unread, now);
        all.unshown.retain(|(_, sprint)| unread.contains(sprint));
        shown
    }

    fn lock(&self) -> MutexGuard<'_, Changes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Changes {
    fn arrange(&mut self, stories: Vec<Story>, unread: &[Option<u64>], now: Moment) -> Vec<Story> {
        self.stories.retain(|(_, at)| now.since(*at) < LAG);
        self.open.retain(|(_, at)| now.since(*at) < LAG);
        self.left.retain(|(.., at)| now.since(*at) < LAG);
        let mut lists: Vec<Option<u64>> = self.open.iter().map(|(x, _)| x.sprint).collect();
        lists.retain(|sprint| !unread.contains(sprint));
        lists.sort_unstable();
        lists.dedup();
        lists.into_iter().fold(stories, |stories, sprint| {
            let seen = ranked(&stories, sprint);
            // One that is known can tell that another one is.
            while self.forget_known(sprint, &seen) {}
            let open = self
                .open
                .iter()
                .filter(|(change, at)| change.sprint == sprint && now.since(*at) < SHOWN);
            let order = open.fold(seen.clone(), |order, (change, _)| change.made_in(&order));
            if order == seen {
                return stories;
            }
            renumbered(stories, sprint, &order)
        })
    }

    /// Returns whether there were any.
    fn forget_known(&mut self, sprint: Option<u64>, seen: &[StoryKey]) -> bool {
        let here = |change: &Reordered| change.sprint == sprint;
        let open: Vec<&Reordered> = self
            .open
            .iter()
            .map(|(x, _)| x)
            .filter(|x| here(x))
            .collect();
        let is_old = open.iter().any(|change| change.before == *seen);
        let is_open = |key: &StoryKey| open.iter().any(|change| change.keys.contains(key));
        let is_known = |change: &&Reordered| {
            change.after() == *seen || (!is_old && change.is_shown_by(seen, is_open))
        };
        let known = open.iter().rposition(is_known).map_or(0, |at| at + 1);
        // What was before a known change explains nothing any more.
        let over: Vec<&StoryKey> = open[..known].iter().flat_map(|x| &x.keys).collect();
        self.left.retain(|(key, ..)| !over.contains(&key));
        let unshown = over.into_iter().map(|key| (key.clone(), sprint));
        self.unshown.extend(unshown);
        let mut at = 0;
        self.open.retain(|(change, _)| {
            at += usize::from(here(change));
            !here(change) || at > known
        });
        known > 0
    }
}

impl Reordered {
    /// The order after this change.
    pub fn after(&self) -> Vec<StoryKey> {
        let mut before = self.before.clone();
        before.extend(
            self.keys
                .iter()
                .filter(|key| !self.before.contains(key))
                .cloned(),
        );
        self.made_in(&before)
    }

    /// Makes the change in an order that can lack some stories.
    fn made_in(&self, order: &[StoryKey]) -> Vec<StoryKey> {
        let Some(Place::Before(other) | Place::After(other)) = &self.place else {
            return order.to_vec();
        };
        let mut rest = order.to_vec();
        rest.retain(|key| !self.keys.contains(key));
        let Some(at) = rest.iter().position(|key| key == other) else {
            return order.to_vec();
        };
        let at = at + usize::from(matches!(self.place, Some(Place::After(_))));
        let keys = self.keys.iter().filter(|key| order.contains(key));
        rest.splice(at..at, keys.cloned());
        rest
    }

    /// These stories are in another list now. Returns the places they had.
    fn forget(&mut self, moved: &[StoryKey]) -> impl Iterator<Item = (StoryKey, Spot)> {
        let after = self.after();
        let gone = moved.iter().filter(|key| self.keys.contains(key));
        let spots = gone.flat_map(|key| {
            let spots = [&self.before, &after].map(|order| self.spot_in(order, key));
            spots.into_iter().flatten().map(|spot| (key.clone(), spot))
        });
        let mut spots: Vec<(StoryKey, Spot)> = spots.collect();
        if let Some(Place::Before(other) | Place::After(other)) = &self.place
            && moved.contains(other)
        {
            let spot = self.spot_in(&after, other);
            spots.extend(spot.map(|spot| (other.clone(), spot)));
            self.place = self.place_without(moved, &after);
        }
        self.keys.retain(|key| !moved.contains(key));
        self.before.retain(|key| !moved.contains(key));
        spots.into_iter()
    }

    /// The place in this order beside a story that stays.
    fn place_without(&self, moved: &[StoryKey], order: &[StoryKey]) -> Option<Place> {
        let stays = |key: &&StoryKey| !moved.contains(key) && !self.keys.contains(key);
        let last = order.iter().rposition(|key| self.keys.contains(key))?;
        let next = order[last..].iter().find(stays);
        let place = next.map(|key| Place::Before(key.clone()));
        place.or_else(|| {
            let previous = order[..last].iter().rfind(stays)?;
            Some(Place::After(previous.clone()))
        })
    }

    /// Whether the stories have the place that we gave them. As with a single
    /// one, a neighbor of theirs may have moved. One that we moved too says
    /// nothing. If an old list, or one with pages of different times, has a story
    /// beside that neighbor by accident, we take that for ours.
    fn is_shown_by(&self, seen: &[StoryKey], is_open: impl Fn(&StoryKey) -> bool) -> bool {
        let after = self.after();
        let ends = |order: &[StoryKey]| {
            let is_ours = |key: &StoryKey| self.keys.contains(key);
            let first = order.iter().position(is_ours)?;
            let last = order.iter().rposition(is_ours)?;
            // They came as one group.
            order[first..=last].iter().all(is_ours).then_some(())?;
            let previous = first.checked_sub(1).map(|at| order[at].clone());
            Some((previous, order.get(last + 1).cloned()))
        };
        match (ends(&after), ends(seen)) {
            (Some(ours), Some(now)) => {
                let is_same = |ours: &Option<StoryKey>, now: &Option<StoryKey>| {
                    ours == now && !ours.as_ref().is_some_and(&is_open)
                };
                is_same(&ours.0, &now.0) || is_same(&ours.1, &now.1)
            }
            _ => false,
        }
    }

    fn spot_in(&self, order: &[StoryKey], key: &StoryKey) -> Option<Spot> {
        let at = order.iter().position(|other| other == key)?;
        Some(Spot {
            sprint: self.sprint,
            previous: at.checked_sub(1).map(|at| order[at].clone()),
            next: order.get(at + 1).cloned(),
        })
    }
}

/// Gives the stories of a list this order. They share the ranks they have.
fn renumbered(stories: Vec<Story>, sprint: Option<u64>, order: &[StoryKey]) -> Vec<Story> {
    let here = stories.iter().filter(|story| story.sprint == sprint);
    let mut ranks: Vec<u32> = here.map(|story| story.rank).collect();
    ranks.sort_unstable();
    let new: HashMap<&StoryKey, u32> = order.iter().zip(ranks).collect();
    let place = |story: Story| {
        let rank = new.get(&story.key).filter(|_| story.sprint == sprint);
        let rank = rank.copied().unwrap_or(story.rank);
        Story { rank, ..story }
    };
    stories.into_iter().map(place).collect()
}

#[cfg(test)]
mod tests;
