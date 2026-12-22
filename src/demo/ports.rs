//! The ports of the demo: the made-up sprint, kept in memory.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;

use super::data;
use crate::domain::{Session, Story, StoryKey};
use crate::ports::{Agents, GitHub, GitHubData, Jira, JiraData, PortError, Ports};

/// The story that the demo never lets into the last column, to show a refusal.
const NEEDS_APPROVAL: &str = "PAY-133";

/// Ports with a made-up sprint as it looks at `now`. Changes are kept in memory.
pub fn ports(now: Timestamp) -> Ports {
    let demo = Arc::new(Demo {
        jira: Mutex::new(data::jira(now)),
        github: data::github(now),
        sessions: data::sessions(now),
    });
    Ports {
        jira: demo.clone(),
        github: demo.clone(),
        agents: demo,
    }
}

struct Demo {
    jira: Mutex<JiraData>,
    github: GitHubData,
    sessions: Vec<Session>,
}

impl Demo {
    fn lock(&self) -> MutexGuard<'_, JiraData> {
        // Every change is checked before it is written, so the data stays whole.
        self.jira.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl Jira for Demo {
    async fn fetch(&self) -> Result<JiraData, PortError> {
        Ok(self.lock().clone())
    }

    async fn move_story(&self, key: &StoryKey, from: &str, to: &str) -> Result<(), PortError> {
        move_story(&mut self.lock(), key, from, to)
    }

    async fn rank(&self, key: &StoryKey, before: Option<&StoryKey>) -> Result<(), PortError> {
        rank(&mut self.lock(), key, before)
    }

    async fn set_sprint(&self, keys: &[StoryKey], sprint: Option<u64>) -> Result<(), PortError> {
        set_sprint(&mut self.lock(), keys, sprint)
    }
}

#[async_trait]
impl GitHub for Demo {
    async fn fetch(&self) -> Result<GitHubData, PortError> {
        Ok(self.github.clone())
    }
}

#[async_trait]
impl Agents for Demo {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        Ok(self.sessions.clone())
    }
}

fn find<'a>(data: &'a JiraData, key: &StoryKey) -> Result<&'a Story, PortError> {
    data.stories
        .iter()
        .find(|story| story.key == *key)
        .ok_or_else(|| PortError::Refused(format!("{key} doesn't exist.")))
}

fn move_story(data: &mut JiraData, key: &StoryKey, from: &str, to: &str) -> Result<(), PortError> {
    let story = find(data, key)?;
    if story.column != from {
        let now = story.column.clone();
        return Err(PortError::Changed { now });
    }
    if !data.columns.iter().any(|column| column == to) {
        return Err(PortError::Refused(format!("There is no column {to}.")));
    }
    if key.0 == NEEDS_APPROVAL && data.columns.last().is_some_and(|done| done == to) {
        let why = format!("{key} needs one more approval first.");
        return Err(PortError::Refused(why));
    }
    for story in data.stories.iter_mut().filter(|story| story.key == *key) {
        story.column = to.to_string();
    }
    Ok(())
}

fn rank(data: &mut JiraData, key: &StoryKey, before: Option<&StoryKey>) -> Result<(), PortError> {
    let sprint = find(data, key)?.sprint;
    if let Some(before) = before {
        if find(data, before)?.sprint != sprint {
            let why = format!("{before} is in another list.");
            return Err(PortError::Refused(why));
        }
        if before == key {
            return Ok(());
        }
    }
    let mut list: Vec<&Story> = data.stories.iter().filter(|s| s.sprint == sprint).collect();
    list.sort_by_key(|story| story.rank);
    let mut order: Vec<StoryKey> = list.iter().map(|story| story.key.clone()).collect();
    order.retain(|other| other != key);
    let place = order.iter().position(|other| Some(other) == before);
    order.insert(place.unwrap_or(order.len()), key.clone());
    for (number, ranked) in (1..).zip(&order) {
        for story in data.stories.iter_mut().filter(|s| s.key == *ranked) {
            story.rank = number;
        }
    }
    Ok(())
}

/// Puts the stories at the end of the sprint or the backlog, in the given order.
fn set_sprint(
    data: &mut JiraData,
    keys: &[StoryKey],
    sprint: Option<u64>,
) -> Result<(), PortError> {
    if let Some(id) = sprint.filter(|id| !data.sprints.iter().any(|x| x.id == *id)) {
        return Err(PortError::Refused(format!("There is no sprint {id}.")));
    }
    // All keys are checked first, so that a refusal changes nothing.
    for key in keys {
        find(data, key)?;
    }
    for key in keys {
        let target = data.stories.iter().filter(|s| s.sprint == sprint);
        let last = target.map(|s| s.rank).max().unwrap_or(0);
        for story in data.stories.iter_mut() {
            if story.key == *key && story.sprint != sprint {
                story.sprint = sprint;
                story.rank = last + 1;
            }
        }
    }
    Ok(())
}
