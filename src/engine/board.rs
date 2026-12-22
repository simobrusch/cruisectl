//! Places of stories and single changes to them, as Jira makes them.

use std::{iter, slice};

use crate::domain::{Action, Story, StoryKey};
use crate::ports::{Jira, PortError};

/// One call to Jira and its effect on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Move {
        key: StoryKey,
        from: String,
        to: String,
    },
    Rank {
        key: StoryKey,
        /// The sprint of the story, or `None` for the backlog.
        from: Option<u64>,
        before: Option<StoryKey>,
        /// The stories behind `before`, only to show the rank without it.
        behind: Vec<StoryKey>,
    },
    Sprint {
        keys: Vec<StoryKey>,
        /// The old sprint of each story.
        from: Vec<Option<u64>>,
        sprint: Option<u64>,
    },
}

impl Step {
    pub fn rank(stories: &[Story], key: StoryKey, before: Option<StoryKey>) -> Self {
        Self::Rank {
            from: find(stories, &key).and_then(|story| story.sprint),
            behind: before
                .as_ref()
                .map_or_else(Vec::new, |before| followers(stories, before)),
            key,
            before,
        }
    }

    pub fn sprint(stories: &[Story], keys: Vec<StoryKey>, sprint: Option<u64>) -> Self {
        let old = |key| find(stories, key).and_then(|story| story.sprint);
        Self::Sprint {
            from: keys.iter().map(old).collect(),
            keys,
            sprint,
        }
    }

    pub fn keys(&self) -> &[StoryKey] {
        match self {
            Self::Move { key, .. } | Self::Rank { key, .. } => slice::from_ref(key),
            Self::Sprint { keys, .. } => keys,
        }
    }

    pub fn action(&self) -> Action {
        match self.clone() {
            Self::Move { key, to, .. } => Action::MoveStory { key, to },
            Self::Rank { key, before, .. } => Action::Rank { key, before },
            Self::Sprint { keys, sprint, .. } => Action::SetSprint { keys, sprint },
        }
    }

    pub async fn send(&self, jira: &dyn Jira) -> Result<(), PortError> {
        match self {
            Self::Move { key, from, to } => jira.move_story(key, from, to).await,
            Self::Rank { key, before, .. } => jira.rank(key, before.as_ref()).await,
            Self::Sprint { keys, sprint, .. } => jira.set_sprint(keys, *sprint).await,
        }
    }

    pub fn apply(&self, stories: &mut [Story]) {
        match self {
            Self::Move { key, to, .. } => {
                if let Some(story) = stories.iter_mut().find(|story| story.key == *key) {
                    story.column.clone_from(to);
                }
            }
            Self::Rank { key, before, .. } => {
                if self.fits(stories) {
                    rank(stories, key, before.as_ref());
                }
            }
            Self::Sprint { keys, sprint, .. } => set_sprint(stories, keys, *sprint),
        }
    }

    /// Shows a step that Jira has not made yet. If someone else took the
    /// neighbour of a rank away, the next story behind it marks the place.
    pub fn show(&self, stories: &mut [Story]) {
        match self {
            Self::Rank {
                key,
                from,
                before: Some(before),
                behind,
            } if is_in(stories, key, *from) => {
                let mut places = iter::once(before).chain(behind);
                let place = places.find(|other| *other != key && is_in(stories, other, *from));
                rank(stories, key, place);
            }
            _ => self.apply(stories),
        }
    }

    /// Whether the stories are still where this step expects them.
    pub fn fits(&self, stories: &[Story]) -> bool {
        match self {
            // Jira itself checks the old column.
            Self::Move { .. } => true,
            Self::Rank {
                key, from, before, ..
            } => iter::once(key)
                .chain(before)
                .all(|key| is_in(stories, key, *from)),
            Self::Sprint { keys, from, .. } => {
                let mut places = keys.iter().zip(from);
                places.all(|(key, from)| is_in(stories, key, *from))
            }
        }
    }

    /// A story that is neither where this step takes it from nor where it puts
    /// it. That needs no look at the neighbour of a rank.
    pub fn moved_away<'a>(&self, stories: &'a [Story]) -> Option<&'a Story> {
        match self {
            Self::Move { key, from, to } => {
                find(stories, key).filter(|story| story.column != *from && story.column != *to)
            }
            Self::Rank { key, from, .. } => {
                find(stories, key).filter(|story| story.sprint != *from)
            }
            Self::Sprint { keys, from, sprint } => {
                let mut places = keys.iter().zip(from);
                places.find_map(|(key, from)| {
                    find(stories, key)
                        .filter(|story| story.sprint != *from && story.sprint != *sprint)
                })
            }
        }
    }

    /// Takes the stories from where an earlier step to the same stories takes
    /// them, which was not sent. A rank does not hide where its story is.
    pub fn take_over(&mut self, earlier: &Self) {
        match (self, earlier) {
            (Self::Move { from, .. }, Self::Move { from: old, .. }) => from.clone_from(old),
            (Self::Sprint { from, .. }, Self::Sprint { from: old, .. }) => from.clone_from(old),
            _ => {}
        }
    }

    /// Applies a finished step to data that may be older or newer than it. A
    /// story that is not in the column the step took it from has newer data.
    /// Sprints and ranks have no such sign: `State::keep_orders` keeps newer
    /// ones away while a step is on its way.
    pub fn apply_again(&self, stories: &mut [Story]) {
        match self {
            Self::Move { key, from, .. }
                if find(stories, key).is_some_and(|story| story.column != *from) => {}
            _ => self.apply(stories),
        }
    }

    /// Whether Jira may have made only a part of this step.
    pub fn is_divisible(&self) -> bool {
        self.keys().len() > 1
    }

    /// Whether the stories are where this step puts them.
    pub fn holds(&self, stories: &[Story]) -> bool {
        match self {
            Self::Move { key, to, .. } => find(stories, key).is_some_and(|s| s.column == *to),
            Self::Rank { key, before, .. } => {
                Spot::of(stories, key).is_some_and(|spot| spot.next == *before)
            }
            Self::Sprint { keys, sprint, .. } => keys
                .iter()
                .all(|key| find(stories, key).is_some_and(|s| s.sprint == *sprint)),
        }
    }

    /// Whether a sprint change shows for at least one of its stories.
    pub fn holds_for_any(&self, stories: &[Story]) -> bool {
        match self {
            Self::Sprint { keys, sprint, .. } => keys
                .iter()
                .any(|key| find(stories, key).is_some_and(|s| s.sprint == *sprint)),
            _ => self.holds(stories),
        }
    }
}

/// Where a story stands in its sprint or in the backlog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub sprint: Option<u64>,
    pub previous: Option<StoryKey>,
    pub next: Option<StoryKey>,
}

impl Spot {
    pub fn of(stories: &[Story], key: &StoryKey) -> Option<Self> {
        let sprint = find(stories, key)?.sprint;
        let order = ranked(stories, sprint);
        let at = order.iter().position(|other| other == key)?;
        Some(Self {
            sprint,
            previous: at.checked_sub(1).map(|at| order[at].clone()),
            next: order.get(at + 1).cloned(),
        })
    }

    /// A story that was moved has two new neighbours. With one new neighbour,
    /// it was the other story that moved.
    pub fn is_same_place(&self, now: &Self) -> bool {
        self.sprint == now.sprint && (self.previous == now.previous || self.next == now.next)
    }
}

pub fn find<'a>(stories: &'a [Story], key: &StoryKey) -> Option<&'a Story> {
    stories.iter().find(|story| story.key == *key)
}

/// The keys of a sprint, or of the backlog, in rank order.
pub fn ranked(stories: &[Story], sprint: Option<u64>) -> Vec<StoryKey> {
    let mut list: Vec<&Story> = stories.iter().filter(|s| s.sprint == sprint).collect();
    list.sort_by_key(|story| story.rank);
    list.into_iter().map(|story| story.key.clone()).collect()
}

/// The keys after this one in its sprint or in the backlog.
pub fn followers(stories: &[Story], key: &StoryKey) -> Vec<StoryKey> {
    let sprint = find(stories, key).and_then(|story| story.sprint);
    let order = ranked(stories, sprint);
    order.into_iter().skip_while(|k| k != key).skip(1).collect()
}

fn is_in(stories: &[Story], key: &StoryKey, sprint: Option<u64>) -> bool {
    find(stories, key).is_some_and(|story| story.sprint == sprint)
}

/// Changes nothing if `before` is not in the same list.
fn rank(stories: &mut [Story], key: &StoryKey, before: Option<&StoryKey>) {
    let Some(sprint) = find(stories, key).map(|story| story.sprint) else {
        return;
    };
    let mut order = ranked(stories, sprint);
    order.retain(|other| other != key);
    let place = match before {
        None => order.len(),
        Some(before) => match order.iter().position(|other| other == before) {
            Some(place) => place,
            None => return,
        },
    };
    order.insert(place, key.clone());
    renumber(stories, &order);
}

/// Ranks the stories in this order.
pub fn renumber(stories: &mut [Story], order: &[StoryKey]) {
    for (number, ranked) in (1..).zip(order) {
        for story in stories.iter_mut().filter(|story| story.key == *ranked) {
            story.rank = number;
        }
    }
}

/// Puts the stories at the end of the sprint or the backlog, in the given order.
fn set_sprint(stories: &mut [Story], keys: &[StoryKey], sprint: Option<u64>) {
    for key in keys {
        let target = stories.iter().filter(|story| story.sprint == sprint);
        let last = target.map(|story| story.rank).max().unwrap_or(0);
        let story = stories.iter_mut().find(|story| story.key == *key);
        if let Some(story) = story.filter(|story| story.sprint != sprint) {
            story.sprint = sprint;
            story.rank = last.saturating_add(1);
        }
    }
}
