//! Places of stories and single changes to them, as Jira makes them.

use std::{iter, slice};

use crate::domain::{Action, Column, FieldAnswer, Spot, Status, StatusId, Story, StoryKey, ranked};

/// Where a move ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The column, or the status if only that one will do.
    pub name: String,
    /// The story may get any of these.
    pub statuses: Vec<StatusId>,
    /// What the board shows until Jira has picked one.
    pub shown: Status,
}

impl Target {
    pub fn exactly(status: Status) -> Self {
        Self {
            name: status.name.clone(),
            statuses: vec![status.id.clone()],
            shown: status,
        }
    }

    /// The column that has this status. Only stories know the names of statuses.
    pub fn column_with(id: StatusId, columns: &[Column], stories: &[Story]) -> Self {
        let column = columns.iter().find(|column| column.statuses.contains(&id));
        let known = stories.iter().map(|story| &story.status);
        let known = known.into_iter().find(|status| status.id == id);
        let name = known.map(|status| &status.name);
        let name = name.or(column.map(|column| &column.name)).unwrap_or(&id.0);
        let shown = Status {
            name: name.clone(),
            id,
        };
        match column {
            Some(column) => Self {
                name: column.name.clone(),
                statuses: column.statuses.clone(),
                shown,
            },
            None => Self::exactly(shown),
        }
    }

    pub fn has(&self, story: &Story) -> bool {
        self.statuses.contains(&story.status.id)
    }
}

/// One change of the board, which is one call to Jira.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Move {
        key: StoryKey,
        from: Status,
        to: Target,
        via: Option<String>,
        fields: Vec<FieldAnswer>,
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
            Self::Move {
                key,
                to,
                via,
                fields,
                ..
            } => Action::MoveStory {
                key,
                to: to.shown.id,
                via,
                fields,
            },
            Self::Rank { key, before, .. } => Action::Rank { key, before },
            Self::Sprint { keys, sprint, .. } => Action::SetSprint { keys, sprint },
        }
    }

    pub fn apply(&self, stories: &mut [Story]) {
        match self {
            Self::Move { key, to, .. } => {
                let story = stories.iter_mut().find(|story| story.key == *key);
                if let Some(story) = story.filter(|story| !to.has(story)) {
                    story.status.clone_from(&to.shown);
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
    /// neighbor of a rank away, the next story behind it marks the place.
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
            // Jira itself checks the old status.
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
    /// it. That needs no look at the neighbor of a rank.
    pub fn moved_away<'a>(&self, stories: &'a [Story]) -> Option<&'a Story> {
        match self {
            Self::Move { key, from, to, .. } => {
                find(stories, key).filter(|story| story.status.id != from.id && !to.has(story))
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

    /// What is left of the step without these stories. If one of them is the
    /// neighbor of a rank, the next story behind it marks the place. With none
    /// left, the story is at the end, where the sprint change put it.
    pub fn without(self, gone: &[StoryKey]) -> Option<Self> {
        let is_left = |key: &StoryKey| !gone.contains(key);
        match self {
            Self::Move { ref key, .. } => is_left(key).then_some(self),
            Self::Rank {
                key,
                from,
                before,
                behind,
            } => {
                let is_last = before.is_none();
                let mut places = before.into_iter().chain(behind).filter(is_left);
                let before = places.next();
                let has_place = is_last || before.is_some();
                (is_left(&key) && has_place).then(|| Self::Rank {
                    before,
                    behind: places.collect(),
                    key,
                    from,
                })
            }
            Self::Sprint { keys, from, sprint } => {
                let places = keys.into_iter().zip(from);
                let (keys, from): (Vec<_>, Vec<_>) = places.filter(|(key, _)| is_left(key)).unzip();
                (!keys.is_empty()).then_some(Self::Sprint { keys, from, sprint })
            }
        }
    }

    /// Applies a finished step to data that may be older or newer than it. A
    /// story without the status that the step took it from has newer data.
    /// Sprints and ranks have no such sign: `State::keep_orders` keeps newer
    /// ones away while a step is on its way.
    pub fn apply_again(&self, stories: &mut [Story]) {
        match self {
            Self::Move { key, from, .. }
                if find(stories, key).is_some_and(|story| story.status.id != from.id) => {}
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
            Self::Move { key, to, .. } => find(stories, key).is_some_and(|s| to.has(s)),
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

pub fn find<'a>(stories: &'a [Story], key: &StoryKey) -> Option<&'a Story> {
    stories.iter().find(|story| story.key == *key)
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
