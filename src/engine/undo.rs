//! The way back from a change.

use super::board::{Step, Target, find, followers};
use super::change::Change;
use super::text::{self, OLD_PLACES, missing, moved_between};
use crate::domain::{Spot, Status, StatusId, Story, StoryKey, ranked};
use crate::ports::JiraData;

/// Where the stories of a change were before it, and where it put them.
#[derive(Clone, Debug)]
pub enum Back {
    Status {
        key: StoryKey,
        old: Status,
        ours: Status,
        /// Until Jira has answered, it may have picked any of these.
        possible: Vec<StatusId>,
    },
    Rank {
        old: Place,
        ours: Spot,
    },
    Sprint {
        /// Without the stories that were in the sprint already.
        old: Vec<Place>,
        ours: Option<u64>,
    },
}

/// A place in a sprint or in the backlog.
#[derive(Clone, Debug)]
pub struct Place {
    key: StoryKey,
    sprint: Option<u64>,
    /// The stories behind it. The first one that is still there marks the place.
    followers: Vec<StoryKey>,
}

/// A finished change that can be undone.
#[derive(Clone, Debug)]
pub struct Undo {
    /// The number of the change. A higher one started later.
    pub id: u64,
    /// The number that the client gave it.
    pub request: u64,
    /// What it did, for the user.
    pub what: String,
    pub back: Back,
}

impl Undo {
    /// `back` is the part of the change that Jira made.
    pub fn of(change: &Change, back: Back) -> Self {
        Self {
            id: change.id,
            request: change.request,
            what: text::what_moved(&back.keys(), &change.place),
            back,
        }
    }
}

/// The steps back and the place to name, such as `to Sprint 42`.
pub struct WayBack {
    pub keys: Vec<StoryKey>,
    pub place: String,
    pub steps: Vec<Step>,
}

impl Back {
    /// Remembers what the step is about to change; `None` if that is nothing.
    pub fn before(step: &Step, stories: &[Story]) -> Option<Self> {
        match step {
            Step::Move { key, from, to, .. } => {
                (!to.statuses.contains(&from.id)).then(|| Self::Status {
                    key: key.clone(),
                    old: from.clone(),
                    ours: to.shown.clone(),
                    possible: to.statuses.clone(),
                })
            }
            Step::Rank { key, .. } => (!step.holds(stories)).then(|| {
                let mut after = stories.to_vec();
                step.apply(&mut after);
                Self::Rank {
                    old: Place::of(key, stories),
                    ours: Spot::of(&after, key).unwrap_or_default(),
                }
            }),
            Step::Sprint { keys, sprint, .. } => {
                let mut moving: Vec<&Story> = stories
                    .iter()
                    .filter(|story| keys.contains(&story.key) && story.sprint != *sprint)
                    .collect();
                moving.sort_by_key(|story| (story.sprint, story.rank));
                let places = moving.iter().map(|story| Place::of(&story.key, stories));
                (!moving.is_empty()).then(|| Self::Sprint {
                    old: places.collect(),
                    ours: *sprint,
                })
            }
        }
    }

    /// Adjusts to what became of the finished change. Other stories may have
    /// moved next to a ranked one in the meantime.
    pub fn after(self, stories: &[Story]) -> Self {
        match self {
            Self::Rank { old, ours } => {
                let now = Spot::of(stories, &old.key).filter(|now| ours.is_same_place(now));
                Self::Rank {
                    old,
                    ours: now.unwrap_or(ours),
                }
            }
            other => other,
        }
    }

    /// Jira picked this status for the story; `None` if it is back where it was.
    pub fn with_status(self, picked: &Status) -> Option<Self> {
        match self {
            Self::Status { key, old, .. } => (old.id != picked.id).then(|| Self::Status {
                key,
                old,
                ours: picked.clone(),
                possible: vec![picked.id.clone()],
            }),
            other => Some(other),
        }
    }

    /// Leaves out stories that did not change; `None` if none is left.
    pub fn without(self, refused: &[StoryKey]) -> Option<Self> {
        match self {
            Self::Sprint { mut old, ours } => {
                old.retain(|place| !refused.contains(&place.key));
                (!old.is_empty()).then_some(Self::Sprint { old, ours })
            }
            other => Some(other),
        }
    }

    /// The part of the change that Jira made; `None` if it made nothing.
    pub fn made(self, stories: &[Story]) -> Option<Self> {
        match self {
            Self::Status {
                ref key,
                ref possible,
                ..
            } => {
                let story = find(stories, key)?;
                let is_made = possible.contains(&story.status.id);
                self.with_status(&story.status).filter(|_| is_made)
            }
            Self::Rank { ref old, ref ours } => Spot::of(stories, &old.key)
                .is_some_and(|now| ours.is_same_place(&now))
                .then_some(self),
            Self::Sprint { mut old, ours } => {
                old.retain(|place| find(stories, &place.key).is_some_and(|s| s.sprint == ours));
                (!old.is_empty()).then_some(Self::Sprint { old, ours })
            }
        }
    }

    pub fn keys(&self) -> Vec<StoryKey> {
        match self {
            Self::Status { key, .. } => vec![key.clone()],
            Self::Rank { old, .. } => vec![old.key.clone()],
            Self::Sprint { old, .. } => old.iter().map(|place| place.key.clone()).collect(),
        }
    }

    /// Says why if a story is gone or someone else moved it. Jira itself
    /// checks the status of a move, so that is not done here.
    pub fn way_back(&self, board: &JiraData) -> Result<WayBack, String> {
        let keys = self.keys();
        if let Some(gone) = keys.iter().find(|key| find(&board.stories, key).is_none()) {
            return Err(missing(gone));
        }
        let (place, steps) = match self {
            Self::Status { key, old, ours, .. } => {
                let step = Step::Move {
                    key: key.clone(),
                    from: ours.clone(),
                    to: Target::exactly(old.clone()),
                    via: None,
                    fields: Vec::new(),
                };
                (format!("to {}", old.name), vec![step])
            }
            Self::Rank { old, ours } => rank_back(old, ours, board)?,
            Self::Sprint { old, ours } => sprint_back(old, *ours, board)?,
        };
        Ok(WayBack { keys, place, steps })
    }
}

impl Place {
    fn of(key: &StoryKey, stories: &[Story]) -> Self {
        Self {
            key: key.clone(),
            sprint: find(stories, key).and_then(|story| story.sprint),
            followers: followers(stories, key),
        }
    }

    /// The step back into the old order, once the story is in the right list.
    fn rank(&self, stories: &[Story]) -> Step {
        let list = ranked(stories, self.sprint);
        let before = self.followers.iter().find(|key| list.contains(key));
        Step::rank(stories, self.key.clone(), before.cloned())
    }
}

fn rank_back(old: &Place, ours: &Spot, board: &JiraData) -> Result<(String, Vec<Step>), String> {
    let now = Spot::of(&board.stories, &old.key);
    if let Some(now) = &now
        && !ours.is_same_place(now)
    {
        let [was, now] = [ours, now].map(|spot| spot.name(&board.list_name(spot.sprint)));
        return Err(moved_between(&old.key, &was, &now));
    }
    let step = old.rank(&board.stories);
    Ok((rank_place(&step), vec![step]))
}

/// How the target of a rank step reads.
pub fn rank_place(step: &Step) -> String {
    match step {
        Step::Rank {
            before: Some(before),
            ..
        } => format!("before {before}"),
        _ => "to the end".into(),
    }
}

/// Where each story is when its turn to be ranked comes.
pub fn places_to_leave<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    stories: &[Story],
) -> Vec<(StoryKey, Spot)> {
    let mut stories = stories.to_vec();
    let mut places = Vec::new();
    for step in steps {
        if let Step::Rank { key, .. } = step {
            places.extend(Spot::of(&stories, key).map(|spot| (key.clone(), spot)));
        }
        step.apply(&mut stories);
    }
    places
}

/// `ours` is the sprint that the change put the stories into.
fn sprint_back(
    places: &[Place],
    ours: Option<u64>,
    board: &JiraData,
) -> Result<(String, Vec<Step>), String> {
    let moved = places
        .iter()
        .filter_map(|place| find(&board.stories, &place.key))
        .find(|story| story.sprint != ours);
    if let Some(story) = moved {
        let [was, now] = [ours, story.sprint].map(|sprint| board.list_name(sprint));
        return Err(moved_between(&story.key, &was, &now));
    }
    let groups: Vec<&[Place]> = places.chunk_by(|a, b| a.sprint == b.sprint).collect();
    let place = match groups.as_slice() {
        [group] => format!("to {}", board.list_name(group[0].sprint)),
        _ => format!("to {OLD_PLACES}"),
    };
    Ok((place, groups_back(&groups, &board.stories)))
}

/// Jira puts stories at the end of a sprint, so each one is ranked afterwards.
/// First all go back to their lists, since a rank can fail.
fn groups_back(groups: &[&[Place]], stories: &[Story]) -> Vec<Step> {
    let mut stories = stories.to_vec();
    let mut steps = Vec::new();
    for group in groups {
        let keys = group.iter().map(|place| place.key.clone()).collect();
        let sprint = Step::sprint(&stories, keys, group[0].sprint);
        sprint.apply(&mut stories);
        steps.push(sprint);
    }
    for group in groups {
        // The last one first: it can mark the place of those before it.
        for place in group.iter().rev() {
            let rank = place.rank(&stories);
            if !rank.holds(&stories) {
                rank.apply(&mut stories);
                steps.push(rank);
            }
        }
    }
    steps
}
