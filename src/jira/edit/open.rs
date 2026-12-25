//! Opens a story for editing.

use std::collections::BTreeMap;

use serde_json::Value;

use super::super::adf;
use super::super::create::people;
use super::super::fields::kind;
use super::super::wire::{text, unexpected};
use super::super::writer::Writer;
use super::blocks::NOT_SHOWN;
use super::now::{Now, gone};
use crate::domain::{
    Base, Choice, ESTIMATE, FormField, FormKind, OpenStory, StoryKey, TEXT, TITLE,
};
use crate::jira::details;
use crate::ports::PortError;

/// Shown even if they can't be changed, with the usual names.
const SHOWN: [(&str, &str); 4] = [
    ("labels", "Labels"),
    ("parent", "Parent"),
    ("priority", "Priority"),
    ("assignee", "Assignee"),
];
const NO_RIGHT: &str = "Your Jira account may not edit this story.";
const NOT_ON_SCREEN: &str = "This project's edit screen in Jira doesn't have this field.";
const NOT_HERE: &str = "This field can only be changed in your browser.";
const SUB_TASK: &str = "This is a sub-task. You can move it to another story in your browser.";

impl Writer<'_> {
    /// `site` is the host name for the address that people open.
    pub async fn open_story(&self, key: &StoryKey, site: &str) -> Result<OpenStory, PortError> {
        let path = details::path(key)?;
        let estimate = self.outline().await?.estimate;
        let now = self.now_of(key, &path, estimate.as_deref());
        let (now, screen) = tokio::try_join!(now, self.screen(key, &path))?;
        let project = text(&now.raw["project"]["key"]);
        let project = project.unwrap_or_else(|| project_of(key));
        let people = if screen.get("assignee").is_some() {
            people(self.client, &project).await?
        } else {
            Vec::new()
        };
        Ok(opened(now, &screen, &people, key, site))
    }

    /// The fields on the edit screen of the story, by their IDs.
    pub(super) async fn screen(&self, key: &StoryKey, path: &str) -> Result<Value, PortError> {
        let path = format!("{path}/editmeta");
        let found = self.client.read::<Value>(&path, &[]).await;
        let mut found = found.map_err(|failure| gone(key, failure))?;
        let fields = found["fields"].take();
        if fields.is_object() {
            Ok(fields)
        } else {
            Err(unexpected())
        }
    }
}

/// The story as the form shows it. `screen` has the fields that can be edited.
pub(super) fn opened(
    now: Now,
    screen: &Value,
    people: &[Choice],
    key: &StoryKey,
    site: &str,
) -> OpenStory {
    let project = text(&now.raw["project"]["key"]);
    let project = project.unwrap_or_else(|| project_of(key));
    let description = &now.values[TEXT];
    let opened = if description.is_null() {
        Ok(String::new())
    } else {
        adf::open(description).map(|story| story.text().to_string())
    };
    let mut locked = locked(&now, screen);
    if let Err(why) = &opened {
        let why = format!("{why} Edit it in your browser.");
        locked.entry(TEXT.into()).or_insert(why);
    }
    let fields = SHOWN.map(|(id, name)| shown(id, name, &screen[id], &now.raw[id], people));
    let key = now.key.map_or_else(|| key.clone(), StoryKey);
    OpenStory {
        id: now.id,
        project,
        kind: text(&now.raw["issuetype"]["name"]).unwrap_or_default(),
        url: format!("https://{site}/browse/{key}"),
        key,
        base: Base::new(now.values, opened.unwrap_or_else(|_| NOT_SHOWN.into())),
        fields: fields.into(),
        locked,
    }
}

fn project_of(key: &StoryKey) -> String {
    let project = key.0.rsplit_once('-').map(|(project, _)| project);
    project.unwrap_or_default().into()
}

fn locked(now: &Now, screen: &Value) -> BTreeMap<String, String> {
    let has_right = screen.as_object().is_some_and(|fields| !fields.is_empty());
    let is_sub_task = now.raw["issuetype"]["subtask"] == true;
    let why = |id: &str| match (id, &screen[id]) {
        _ if !has_right => Some(NO_RIGHT),
        // The board can change it without the screen.
        (ESTIMATE, _) => None,
        ("parent", _) if is_sub_task => Some(SUB_TASK),
        (_, Value::Null) => Some(NOT_ON_SCREEN),
        (TITLE | TEXT, _) => None,
        (id, field) => kind(id, field).is_none().then_some(NOT_HERE),
    };
    let ids = now.values.keys();
    ids.filter_map(|id| Some((id.clone(), why(id)?.to_string())))
        .collect()
}

/// A field with its value of now among the options.
fn shown(id: &str, name: &str, field: &Value, now: &Value, people: &[Choice]) -> FormField {
    let with_now = |mut options: Vec<Choice>, via: &str, label: &str| {
        let here = text(&now[via]).map(|via| Choice {
            label: text(&now[label]).unwrap_or_else(|| via.clone()),
            via,
        });
        let is_new = |one: &Choice| options.iter().all(|option| option.via != one.via);
        let here = here.filter(is_new);
        options.extend(here);
        options
    };
    let kind = match (id, kind(id, field)) {
        ("labels", _) => FormKind::Labels,
        ("parent", _) => FormKind::Parent,
        ("assignee", _) => FormKind::Person(with_now(people.into(), "accountId", "displayName")),
        (_, Some(FormKind::One(options))) => FormKind::One(with_now(options, "id", "name")),
        _ => FormKind::One(with_now(Vec::new(), "id", "name")),
    };
    FormField {
        id: id.into(),
        name: text(&field["name"]).unwrap_or_else(|| name.into()),
        kind,
        is_required: field["required"] == true,
    }
}
