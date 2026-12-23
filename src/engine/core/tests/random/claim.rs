//! What must stay true after one of our changes was answered.

use std::collections::HashMap;

use super::super::fake::name_of;
use super::super::ranked;
use crate::domain::{Action, Story};

#[derive(Clone, Debug)]
pub enum Claim {
    /// The story has one of these statuses.
    Status(String, Vec<String>),
    Sprint(String, Option<u64>),
    /// The first story stands before the second.
    Order(String, String),
}

impl Claim {
    /// Nothing for a rank in an otherwise empty list, and for an undo.
    pub fn of(action: &Action, stories: &[Story]) -> Vec<Self> {
        match action {
            Action::MoveStory { key, to, .. } => {
                let names = statuses_with(name_of(to));
                let names = names.into_iter().map(String::from).collect();
                vec![Self::Status(key.0.clone(), names)]
            }
            Action::SetSprint { keys, sprint } => keys
                .iter()
                .map(|key| Self::Sprint(key.0.clone(), *sprint))
                .collect(),
            Action::Rank { key, before } => {
                let before = before.as_ref().map(|before| before.0.as_str());
                Self::rank(&key.0, before, stories).into_iter().collect()
            }
            Action::Undo { .. } | Action::SkipUndo => Vec::new(),
        }
    }

    pub fn rank(name: &str, before: Option<&str>, stories: &[Story]) -> Option<Self> {
        if let Some(before) = before {
            return Some(Self::Order(name.into(), before.into()));
        }
        let mut list = ranked(stories.to_vec(), sprint_of(stories, name));
        list.retain(|other| other != name);
        Some(Self::Order(list.pop()?, name.into()))
    }

    pub fn stories(&self) -> Vec<&String> {
        match self {
            Self::Status(name, _) | Self::Sprint(name, _) => vec![name],
            Self::Order(first, second) => vec![first, second],
        }
    }

    pub fn holds(&self, stories: &[Story]) -> bool {
        match self {
            Self::Status(name, statuses) => statuses.contains(&find(stories, name).status.name),
            Self::Sprint(name, sprint) => sprint_of(stories, name) == *sprint,
            Self::Order(first, second) => {
                let (first, second) = (find(stories, first), find(stories, second));
                first.sprint == second.sprint && first.rank < second.rank
            }
        }
    }
}

/// The statuses of the column that has this one.
pub fn statuses_with(name: &'static str) -> Vec<&'static str> {
    match name {
        "Done" => vec!["Done", "Released"],
        other => vec![other],
    }
}

pub fn find<'a>(stories: &'a [Story], name: &str) -> &'a Story {
    let story = stories.iter().find(|story| story.key.0 == name);
    story.expect("known story")
}

pub fn sprint_of(stories: &[Story], name: &str) -> Option<u64> {
    find(stories, name).sprint
}

/// A story that a colleague put into an unread list is in none of ours.
pub fn is_in(stories: &[Story], name: &str, list: Option<u64>) -> bool {
    let mut stories = stories.iter();
    stories.any(|story| story.key.0 == name && story.sprint == list)
}

/// How often each story was changed. A claim ends with the next change.
#[derive(Default)]
pub struct Touches(HashMap<String, u32>);

impl Touches {
    pub fn add<'a>(&mut self, names: impl IntoIterator<Item = &'a String>) {
        for name in names {
            *self.0.entry(name.clone()).or_default() += 1;
        }
    }

    pub fn of(&self, claim: &Claim) -> Vec<u32> {
        let count = |name| self.0.get(name).copied().unwrap_or_default();
        claim.stories().into_iter().map(count).collect()
    }
}
