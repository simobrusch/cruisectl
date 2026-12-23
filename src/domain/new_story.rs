//! A story that Jira doesn't have yet, and what Jira wants to know about it.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Choice, IssueId, StoryKey};

/// What to fill in for a story of one work type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoryForm {
    /// The key of the project, such as `PAY`.
    pub project: String,
    /// The names of all work types, in Jira's order.
    pub kinds: Vec<String>,
    /// The one that this form is for.
    pub kind: String,
    pub fields: Vec<FormField>,
    /// The names of required fields that can't be filled in here. With any, Jira
    /// would refuse the story.
    pub cannot: Vec<String>,
    /// Jira's own text for a new description, as Markdown.
    pub text: Option<String>,
    /// Whether the board has estimates in points.
    pub has_estimate: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormField {
    pub id: String,
    pub name: String,
    pub kind: FormKind,
    pub is_required: bool,
}

/// What goes into a field. The options have Jira's IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FormKind {
    Text,
    /// Markdown. It stays that way until the story goes to Jira.
    LongText,
    Number,
    Date,
    One(Vec<Choice>),
    /// A list, of which one entry can be picked here.
    Many(Vec<Choice>),
    Person(Vec<Choice>),
    /// Words with spaces between them.
    Labels,
    /// The key of the epic.
    Parent,
}

/// A story to create.
#[derive(Clone, Debug, PartialEq)]
pub struct NewStory {
    pub project: String,
    /// The name of the work type.
    pub kind: String,
    pub title: String,
    /// Markdown.
    pub text: String,
    /// By ID, as [`FormField::value`] makes them.
    pub fields: BTreeMap<String, Value>,
    /// In points, if Jira takes it together with the story.
    pub estimate: Option<f32>,
    /// Goes to Jira with the story, to find it again if the answer gets lost.
    pub mark: Uuid,
}

/// A story that Jira has now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    pub id: IssueId,
    pub key: StoryKey,
    /// The names of fields that this work type doesn't have, so that their values
    /// stayed behind.
    pub left_out: Vec<String>,
    /// Whether Jira got the estimate as well.
    pub has_estimate: bool,
}

impl StoryForm {
    /// What to say before anything is typed, if Jira would refuse the story.
    pub fn refusal(&self) -> Option<String> {
        (!self.cannot.is_empty()).then(|| cannot_fill_in(&self.cannot, &self.kind))
    }

    /// The names of the required fields that have no value yet.
    pub fn missing(&self, values: &BTreeMap<String, Value>) -> Vec<&str> {
        let required = self.fields.iter().filter(|field| field.is_required);
        let missing = required.filter(|field| values.get(&field.id).is_none_or(is_empty));
        missing.map(|field| field.name.as_str()).collect()
    }
}

/// What to say if Jira wants these fields and there is no way to fill them in.
pub fn cannot_fill_in(names: &[String], kind: &str) -> String {
    format!(
        "Jira wants {} for a {kind}, which cruisectl can't fill in. \
         Create it in your browser instead.",
        names.join(", ")
    )
}

/// Whether Jira would take this for no value.
pub fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(list) => list.is_empty(),
        _ => false,
    }
}

impl FormField {
    /// What to choose from, if it isn't typed.
    pub fn options(&self) -> Option<&[Choice]> {
        match &self.kind {
            FormKind::One(options) | FormKind::Many(options) | FormKind::Person(options) => {
                Some(options)
            }
            _ => None,
        }
    }

    /// The value for Jira, from a typed text or from the ID of an option. `None`
    /// for an empty text. An error says what is wrong.
    pub fn value(&self, typed: &str) -> Result<Option<Value>, String> {
        let text = typed.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let wrong = |what: &str| format!("{} has to be {what}.", self.name);
        let picked = |options: &[Choice]| {
            let is_there = options.iter().any(|option| option.via == text);
            is_there
                .then_some(text)
                .ok_or_else(|| wrong("one of the options"))
        };
        let value = match &self.kind {
            FormKind::Text => json!(text),
            FormKind::LongText => json!(typed),
            FormKind::Number => {
                let number = text.parse::<f64>().ok().filter(|x| x.is_finite());
                json!(number.ok_or_else(|| wrong("a number, such as 2.5"))?)
            }
            FormKind::Date => {
                let date = text.parse::<Date>();
                let date = date.map_err(|_| wrong("a date, such as 2026-12-31"))?;
                json!(date.to_string())
            }
            FormKind::One(options) => json!({ "id": picked(options)? }),
            FormKind::Many(options) => json!([{ "id": picked(options)? }]),
            FormKind::Person(options) => json!({ "accountId": picked(options)? }),
            FormKind::Labels => json!(text.split_whitespace().collect::<Vec<_>>()),
            FormKind::Parent => {
                let key = text.to_uppercase();
                let number = key.rsplit_once('-').map(|(_, number)| number);
                let is_key = number.is_some_and(|x| x.parse::<u64>().is_ok());
                if !is_key || key.contains(char::is_whitespace) {
                    return Err(wrong("the key of an epic, such as PAY-12"));
                }
                json!({ "key": key })
            }
        };
        Ok(Some(value))
    }

    /// The value as a person reads and types it.
    pub fn shown(&self, value: &Value) -> String {
        let label = |id: &Value| {
            let mut options = self.options().unwrap_or_default().iter();
            let option = options.find(|option| *id == option.via);
            option.map_or_else(|| plain(id), |option| option.label.clone())
        };
        match &self.kind {
            FormKind::One(_) => label(&value["id"]),
            FormKind::Many(_) => {
                let all = value.as_array().into_iter().flatten();
                all.map(|one| label(&one["id"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            FormKind::Person(_) => label(&value["accountId"]),
            FormKind::Parent => plain(&value["key"]),
            FormKind::Labels => {
                let all = value.as_array().into_iter().flatten();
                all.map(plain).collect::<Vec<_>>().join(" ")
            }
            _ => plain(value),
        }
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "new_story_tests.rs"]
mod tests;
