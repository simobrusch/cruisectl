//! The order of the stories in a sprint or in the backlog.

use super::{Story, StoryKey};

/// Where a story stands in its sprint or in the backlog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub sprint: Option<u64>,
    pub previous: Option<StoryKey>,
    pub next: Option<StoryKey>,
}

impl Spot {
    pub fn of(stories: &[Story], key: &StoryKey) -> Option<Self> {
        let sprint = stories.iter().find(|story| story.key == *key)?.sprint;
        let order = ranked(stories, sprint);
        let at = order.iter().position(|other| other == key)?;
        Some(Self {
            sprint,
            previous: at.checked_sub(1).map(|at| order[at].clone()),
            next: order.get(at + 1).cloned(),
        })
    }

    /// A story that was moved has two new neighbors. With one new neighbor,
    /// it was the other story that moved.
    pub fn is_same_place(&self, now: &Self) -> bool {
        self.sprint == now.sprint && (self.previous == now.previous || self.next == now.next)
    }

    /// The place for the user, such as `Sprint 1 (before PAY-2)`.
    pub fn name(&self, list: &str) -> String {
        match &self.next {
            Some(next) => format!("{list} (before {next})"),
            None => format!("{list} (at the end)"),
        }
    }
}

/// The keys of a sprint, or of the backlog, in rank order.
pub fn ranked(stories: &[Story], sprint: Option<u64>) -> Vec<StoryKey> {
    let mut list: Vec<&Story> = stories.iter().filter(|s| s.sprint == sprint).collect();
    list.sort_by_key(|story| story.rank);
    list.into_iter().map(|story| story.key.clone()).collect()
}
