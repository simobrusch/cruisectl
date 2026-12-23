//! One request to Jira, with what we expect to find there, and its answer.

use crate::domain::{Spot, Status, Story, StoryKey, ranked};
use crate::ports::{Jira, Moving, Place, RankMove, Refusal, SprintMove, StatusMove, Unplanned};

use super::board::{Step, find};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Move(StatusMove),
    Rank(RankMove),
    Sprint(SprintMove),
    /// There is nothing to ask for: the story is alone in its list.
    Nothing,
}

/// What Jira did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The story has this status now.
    Moved(Status),
    Ranked,
    /// All stories moved except these.
    Planned(Vec<Refusal>),
}

impl Call {
    /// The request for this step. `stories` are those that Jira is known to
    /// have. `None` if a story of the step is not among them any more.
    pub fn of(step: &Step, stories: &[Story]) -> Option<Self> {
        match step {
            Step::Move {
                key,
                from,
                to,
                via,
                fields,
            } => Some(Self::Move(StatusMove {
                id: find(stories, key)?.id.clone(),
                key: key.clone(),
                expected: from.id.clone(),
                to: to.statuses.clone(),
                via: via.clone(),
                fields: fields.clone(),
            })),
            Step::Rank { key, before, .. } => rank(stories, key, before.as_ref()),
            Step::Sprint { keys, from, sprint } => {
                let moving = |(key, from): (&StoryKey, &Option<u64>)| {
                    Some(Moving {
                        id: find(stories, key)?.id.clone(),
                        key: key.clone(),
                        expected: *from,
                    })
                };
                let stories: Option<Vec<Moving>> = keys.iter().zip(from).map(moving).collect();
                Some(Self::Sprint(SprintMove {
                    stories: stories?,
                    to: *sprint,
                }))
            }
        }
    }

    pub async fn send(&self, jira: &dyn Jira) -> Result<Reply, Unplanned> {
        match self {
            Self::Move(change) => Ok(Reply::Moved(jira.move_story(change).await?)),
            Self::Rank(change) => {
                jira.rank(change).await?;
                Ok(Reply::Ranked)
            }
            Self::Sprint(change) => jira.set_sprint(change).await.map(Reply::Planned),
            Self::Nothing => Ok(Reply::Ranked),
        }
    }
}

/// Jira knows no "last", so that is the place after the last other story.
fn rank(stories: &[Story], key: &StoryKey, before: Option<&StoryKey>) -> Option<Call> {
    let story = find(stories, key)?;
    let place = if let Some(before) = before {
        Place::Before(before.clone())
    } else {
        let mut others = ranked(stories, story.sprint);
        others.retain(|other| other != key);
        match others.pop() {
            Some(last) => Place::After(last),
            None => return Some(Call::Nothing),
        }
    };
    Some(Call::Rank(RankMove {
        id: story.id.clone(),
        key: key.clone(),
        place,
        expected: Spot::of(stories, key)?,
    }))
}
