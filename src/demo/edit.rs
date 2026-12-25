//! Changes of stories in the demo. One has a picture, one a description that
//! can't be edited here, and in one a colleague writes at the same time.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::data::people;
use crate::domain::{
    Block, Changed, Choice, Landed, OpenStory, Person, Story, StoryChange, StoryKey,
};
use crate::jira::{adf, local};
use crate::ports::{JiraData, PortError};

/// The story with a picture in its description.
const HAS_PICTURE: &str = "PAY-142";
/// The story with lists that are nested too deeply for the editor.
const TOO_DEEP: &str = "PAY-148";
/// The story in which a colleague changes the last lines before the first save.
const IS_SHARED: &str = "PAY-139";
const ASKS: &str = "Ask support which shops need it first.";
const ANSWERS: &str = "Lena asked support: three shops need it first.";
const LEVELS: usize = 200;
/// Stories of the demo have no page.
const SITE: &str = "demo.invalid";

/// The stories that somebody opened, as Jira would send them.
#[derive(Default)]
pub(super) struct Issues {
    all: BTreeMap<StoryKey, Value>,
    changed: BTreeSet<StoryKey>,
    has_answered: bool,
}

impl Issues {
    pub fn open(&mut self, data: &JiraData, key: &StoryKey) -> Result<OpenStory, PortError> {
        let story = super::ports::find(data, key)?;
        let people = people().map(|person| Choice {
            via: person.id,
            label: person.name,
        });
        local::open(self.issue(story), &screen(), &people, key, SITE)
    }

    pub fn edit(
        &mut self,
        data: &mut JiraData,
        change: &StoryChange,
    ) -> Result<Changed, PortError> {
        let story = super::ports::find(data, &change.key)?;
        let mut issue = self.issue(story).clone();
        if change.key.0 == IS_SHARED && !self.has_answered {
            self.has_answered = true;
            let content = issue["fields"]["description"]["content"].as_array_mut();
            if let Some(last) = content.and_then(|blocks| blocks.last_mut()) {
                *last = paragraph(ANSWERS);
            }
            self.all.insert(change.key.clone(), issue.clone());
        }
        let (issue, answer) = local::edit(&issue, change)?;
        if let Some(issue) = issue {
            let story = data
                .stories
                .iter_mut()
                .find(|story| story.key == change.key);
            if let Some(story) = story {
                *story = with_fields(story, &issue["fields"]);
            }
            self.all.insert(change.key.clone(), issue);
            self.changed.insert(change.key.clone());
        }
        Ok(answer)
    }

    pub fn find(&mut self, data: &JiraData, change: &StoryChange) -> Result<Landed, PortError> {
        let story = super::ports::find(data, &change.key)?;
        local::find(self.issue(story), change)
    }

    /// The description to read, if somebody edited the story.
    pub fn text(&self, key: &StoryKey) -> Option<Vec<Block>> {
        let issue = self.all.get(self.changed.get(key)?)?;
        Some(adf::read(&issue["fields"]["description"]))
    }

    fn issue(&mut self, story: &Story) -> &Value {
        let new = || issue_of(story);
        self.all.entry(story.key.clone()).or_insert_with(new)
    }
}

fn issue_of(story: &Story) -> Value {
    let mut text = adf::from_markdown(&story.description);
    if let Some(blocks) = text["content"].as_array_mut() {
        blocks.extend(more_text(&story.key.0));
    }
    let person = |person: &Person| json!({"accountId": person.id, "displayName": person.name});
    let sub_task = story.sub_task_of.is_some();
    let parent = story.sub_task_of.as_ref().or(story.epic.as_ref());
    json!({
        "id": story.id.0, "key": story.key.0,
        "fields": {
            "summary": story.title, "description": text, "labels": [],
            "points": story.points,
            "parent": parent.map(|key| json!({"key": key.0})),
            "priority": {"id": "medium", "name": "Medium"},
            "assignee": story.assignee.as_ref().map(person),
            "issuetype": {"name": story.kind, "subtask": sub_task},
        },
    })
}

fn more_text(key: &str) -> Option<Value> {
    match key {
        HAS_PICTURE => Some(json!({"type": "mediaSingle", "content": [
            {"type": "media", "attrs": {
                "type": "file", "id": "1", "collection": "", "alt": "retry-flow.png",
            }},
        ]})),
        TOO_DEEP => {
            let nested = (0..LEVELS).fold(
                paragraph("Deep inside"),
                |inner, _| json!({"type": "blockquote", "content": [inner]}),
            );
            Some(nested)
        }
        IS_SHARED => Some(paragraph(ASKS)),
        _ => None,
    }
}

fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

/// The priority isn't on it, as in many projects.
fn screen() -> Value {
    let field = |name: &str, kind: &str, id: &str| json!({"name": name, "required": id == "summary", "schema": {"type": kind, "system": id}});
    json!({
        "summary": field("Summary", "string", "summary"),
        "description": field("Description", "string", "description"),
        "parent": field("Epic", "issuelink", "parent"),
        "assignee": field("Assignee", "user", "assignee"),
        "labels": {"name": "Labels", "required": false,
                   "schema": {"type": "array", "items": "string", "system": "labels"}},
    })
}

fn with_fields(story: &Story, fields: &Value) -> Story {
    let text = |value: &Value| value.as_str().map(String::from);
    let assignee = text(&fields["assignee"]["accountId"]);
    let epic = text(&fields["parent"]["key"]).filter(|_| story.sub_task_of.is_none());
    #[expect(clippy::cast_possible_truncation, reason = "it was an f32 before")]
    let points = fields["points"].as_f64().map(|points| points as f32);
    let description = adf::open(&fields["description"]);
    Story {
        title: text(&fields["summary"]).unwrap_or_default(),
        description: description.map_or_else(
            |_| story.description.clone(),
            |open| open.text().trim_end().to_string(),
        ),
        assignee: people()
            .into_iter()
            .find(|person| Some(&person.id) == assignee.as_ref()),
        epic: epic.map(StoryKey),
        points,
        ..story.clone()
    }
}
