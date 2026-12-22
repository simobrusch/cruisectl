//! Which sprints and orders may be out of date, and how to find out.
//!
//! A fetch that overlaps with our own change of a sprint or an order may or may
//! not have seen it, and nothing in its data tells which. So the engine does
//! not guess: it keeps what it has and asks Jira again when the change is done.

use std::collections::BTreeSet;

use super::board::{Step, find, renumber};
use super::change::{Change, Progress};
use super::state::State;
use crate::domain::{Story, StoryKey, ranked};

/// A sprint, or `None` for the backlog.
type List = Option<u64>;

#[derive(Default)]
pub struct Orders {
    /// The lists whose order we changed at any time during the running fetch.
    touched: BTreeSet<List>,
    /// The stories whose sprint we changed at any time during it.
    moving: BTreeSet<StoryKey>,
    /// The lists whose order only a new fetch can tell.
    in_doubt: BTreeSet<List>,
    /// Whether this round of syncing already had its extra fetch.
    asked_again: bool,
}

#[cfg(test)]
impl Orders {
    pub fn in_doubt(&self) -> &BTreeSet<List> {
        &self.in_doubt
    }
}

impl State {
    /// A sync starts, which allows one extra fetch.
    pub fn begin_round(&mut self) {
        self.orders.asked_again = false;
    }

    pub fn begin_fetch(&mut self) {
        self.settled.clear();
        self.orders.touched = self.lists_on_their_way();
        let waiting = self.changes.iter().filter(|change| !change.is_answered());
        self.orders.moving = waiting.flat_map(moving).cloned().collect();
    }

    /// Lists that Jira may be changing for us right now.
    fn lists_on_their_way(&self) -> BTreeSet<List> {
        let waiting = self.changes.iter().filter(|change| !change.is_answered());
        waiting.flat_map(lists).collect()
    }

    /// Call this before the change is added to the others.
    pub fn touch_orders(&mut self, change: &Change) {
        self.orders.moving.extend(moving(change).iter().cloned());
        let others = self.lists_on_their_way();
        for list in lists(change) {
            self.orders.touched.insert(list);
            // Jira may make the two changes in another order than it answers.
            if others.contains(&list) {
                self.orders.in_doubt.insert(list);
            }
        }
    }

    /// The change goes on with its next step.
    pub fn goes_on(&mut self, id: u64) {
        for change in self.changes.iter_mut().filter(|change| change.id == id) {
            change.progress = Progress::NotSent;
            self.orders.touched.extend(lists(change));
            self.orders.moving.extend(moving(change).iter().cloned());
        }
    }

    /// Whether the last fetch could not tell what this change needs.
    pub fn is_in_doubt(&self, change: &Change) -> bool {
        change.steps.iter().any(|step| {
            let is_doubtful =
                |list| matches!(step, Step::Rank { .. }) && self.orders.in_doubt.contains(&list);
            target(step).is_some_and(is_doubtful) || self.is_unread(step)
        })
    }

    /// Whether the last fetch did not get to see the stories of this step or
    /// the list that they go to.
    pub fn is_unread(&self, step: &Step) -> bool {
        let stories = &self.board.stories;
        let mut stories = step.keys().iter().filter_map(|key| find(stories, key));
        target(step).is_some_and(|list| self.unread.lists.contains(&list))
            || stories.any(|story| self.unread.has(story))
    }

    /// Whether another fetch can help. For a list that could not be read, the
    /// next sync is soon enough.
    pub fn has_doubts(&self) -> bool {
        !self.orders.in_doubt.is_subset(&self.unread.lists)
    }

    /// Whether to fetch once more now. Says so at most once per round.
    pub fn ask_again(&mut self) -> bool {
        let settled = self.lists_on_their_way().is_disjoint(&self.orders.in_doubt);
        let ask = self.has_doubts() && settled && !self.orders.asked_again;
        self.orders.asked_again |= ask;
        ask
    }

    /// Keeps the sprint of the moving stories and the order of the touched
    /// lists; all else is as fetched.
    pub fn keep_orders(&mut self, fetched: &mut [Story]) {
        for story in fetched.iter_mut() {
            if self.orders.moving.contains(&story.key)
                && let Some(known) = find(&self.board.stories, &story.key)
            {
                story.sprint = known.sprint;
            }
        }
        for list in &self.orders.touched {
            keep_order(fetched, &self.board.stories, *list);
        }
        let still = self.orders.in_doubt.intersection(&self.unread.lists);
        self.orders.in_doubt = still.chain(&self.orders.touched).copied().collect();
    }
}

fn lists(change: &Change) -> impl Iterator<Item = List> {
    change.steps.iter().filter_map(target)
}

/// The list in which the step puts its stories.
fn target(step: &Step) -> Option<List> {
    match step {
        Step::Move { .. } => None,
        Step::Rank { from, .. } => Some(*from),
        Step::Sprint { sprint, .. } => Some(*sprint),
    }
}

/// The stories whose sprint the next call changes. Later calls do not count:
/// they must see where the stories are by then.
fn moving(change: &Change) -> &[StoryKey] {
    match change.steps.front() {
        Some(Step::Sprint { keys, .. }) => keys,
        _ => &[],
    }
}

/// Orders a list as in `known`. A new story stays behind the one it follows.
fn keep_order(fetched: &mut [Story], known: &[Story], list: List) {
    let now = ranked(fetched, list);
    let mut order = ranked(known, list);
    order.retain(|key| now.contains(key));
    let mut previous: Option<&StoryKey> = None;
    for key in &now {
        if !order.contains(key) {
            let after = order.iter().position(|other| Some(other) == previous);
            order.insert(after.map_or(0, |at| at + 1), key.clone());
        }
        previous = Some(key);
    }
    renumber(fetched, &order);
}
