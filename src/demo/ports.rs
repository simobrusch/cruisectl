//! The ports of the demo: the made-up sprint, kept in memory.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;

use super::data;
use crate::domain::{Choice, FieldAsk, Session, Spot, Status, Story, StoryKey, ranked};
use crate::ports::{
    Agents, Ask, Fetched, GitHub, GitHubData, Jira, JiraData, Moving, Place, PortError, Ports,
    RankMove, Refusal, SprintMove, StatusMove,
};

/// The story that the demo never lets into the last column, to show a refusal.
const NEEDS_APPROVAL: &str = "PAY-133";
/// The story that only gets there with a resolution.
const NEEDS_RESOLUTION: &str = "PAY-148";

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
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        Ok(Fetched {
            data: Some(self.lock().clone()),
            missing: Vec::new(),
            problems: Vec::new(),
        })
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        move_story(&mut self.lock(), change)
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        rank(&mut self.lock(), change)
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, PortError> {
        set_sprint(&mut self.lock(), change)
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

fn move_story(data: &mut JiraData, change: &StatusMove) -> Result<Status, PortError> {
    let key = &change.key;
    let story = find(data, key)?;
    if story.status.id != change.expected {
        let now = story.status.name.clone();
        return Err(PortError::Changed { now });
    }
    if change.to.contains(&story.status.id) {
        return Ok(story.status.clone());
    }
    let Some(target) = change.to.iter().find_map(data::status_of) else {
        let names: Vec<&str> = change.to.iter().map(|id| id.0.as_str()).collect();
        let why = format!("There is no status {}.", names.join(" or "));
        return Err(PortError::Refused(why));
    };
    let done = data.columns.last();
    if done.is_some_and(|done| done.statuses.contains(&target.id)) {
        may_be_done(change)?;
    }
    for story in data.stories.iter_mut().filter(|story| story.key == *key) {
        story.status = target.clone();
    }
    Ok(target)
}

/// What two stories need before they can be done.
fn may_be_done(change: &StatusMove) -> Result<(), PortError> {
    let key = &change.key;
    if key.0 == NEEDS_APPROVAL {
        let why = format!("{key} needs one more approval first.");
        return Err(PortError::Refused(why));
    }
    let resolution = resolution();
    let is_answered = change.fields.iter().any(|answer| {
        let mut options = resolution.options.iter();
        answer.id == resolution.id && options.any(|option| option.via == answer.value)
    });
    if key.0 == NEEDS_RESOLUTION && !is_answered {
        return Err(PortError::NeedsFields(vec![resolution]));
    }
    Ok(())
}

fn resolution() -> FieldAsk {
    let option = |(via, label): (&str, &str)| Choice {
        via: via.into(),
        label: label.into(),
    };
    FieldAsk {
        id: "resolution".into(),
        name: "Resolution".into(),
        options: [("1", "Fixed"), ("2", "Cannot reproduce")]
            .map(option)
            .into(),
    }
}

fn rank(data: &mut JiraData, change: &RankMove) -> Result<(), PortError> {
    let RankMove { key, place, .. } = change;
    let sprint = find(data, key)?.sprint;
    let now = Spot::of(&data.stories, key);
    if !now.is_some_and(|now| change.expected.is_same_place(&now)) {
        let now = if sprint == change.expected.sprint {
            "another place".into()
        } else {
            sprint_name(data, sprint)
        };
        return Err(PortError::Changed { now });
    }
    let (Place::Before(other) | Place::After(other)) = place;
    if find(data, other)?.sprint != sprint {
        let why = format!("{other} is in another list.");
        return Err(PortError::Refused(why));
    }
    if other == key {
        return Ok(());
    }
    let mut order = ranked(&data.stories, sprint);
    order.retain(|story| story != key);
    let at = order.iter().position(|story| story == other);
    let at = at.unwrap_or(order.len());
    let is_after = matches!(place, Place::After(_));
    order.insert(at + usize::from(is_after), key.clone());
    for (number, ranked) in (1..).zip(&order) {
        for story in data.stories.iter_mut().filter(|s| s.key == *ranked) {
            story.rank = number;
        }
    }
    Ok(())
}

fn sprint_name(data: &JiraData, id: Option<u64>) -> String {
    let sprint = data.sprints.iter().find(|sprint| Some(sprint.id) == id);
    sprint.map_or_else(|| "the backlog".into(), |sprint| sprint.name.clone())
}

/// Puts the stories at the end of the sprint or the backlog, in the given order.
fn set_sprint(data: &mut JiraData, change: &SprintMove) -> Result<Vec<Refusal>, PortError> {
    let sprint = change.to;
    if let Some(id) = sprint.filter(|id| !data.sprints.iter().any(|x| x.id == *id)) {
        return Err(PortError::Refused(format!("There is no sprint {id}.")));
    }
    // All keys are checked first, so that a refusal changes nothing.
    let mut refused = Vec::new();
    for Moving { key, expected, .. } in &change.stories {
        let now = find(data, key)?.sprint;
        if now != *expected {
            let now = sprint_name(data, now);
            let (key, why) = (key.clone(), PortError::Changed { now }.to_string());
            refused.push(Refusal { key, why });
        }
    }
    let is_refused = |key: &StoryKey| refused.iter().any(|story| story.key == *key);
    for Moving { key, .. } in change.stories.iter().filter(|x| !is_refused(&x.key)) {
        let target = data.stories.iter().filter(|s| s.sprint == sprint);
        let last = target.map(|s| s.rank).max().unwrap_or(0);
        for story in &mut data.stories {
            if story.key == *key && story.sprint != sprint {
                story.sprint = sprint;
                story.rank = last + 1;
            }
        }
    }
    Ok(refused)
}
