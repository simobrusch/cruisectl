//! A story of Jira that the user edits, and what became of the change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{FormField, IssueId, StoryInput, StoryKey, is_empty};

/// The IDs of the fields that every form has. The others have those of Jira.
pub const TITLE: &str = "summary";
pub const TEXT: &str = "description";
/// Our own name, because each site has another one.
pub const ESTIMATE: &str = "estimate";

/// What a story has, by the ID of the field: values as [`FormField::value`]
/// makes them, and `null` for nothing. The description is the document of Jira.
pub type StoryValues = BTreeMap<String, Value>;

/// A story as Jira has it, ready to be edited.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenStory {
    pub id: IssueId,
    pub key: StoryKey,
    pub project: String,
    /// The name of the work type.
    pub kind: String,
    /// Its page in Jira.
    pub url: String,
    pub values: StoryValues,
    /// The description as Markdown, empty if it can't be edited here.
    pub text: String,
    /// All but the title, the description and the estimate.
    pub fields: Vec<FormField>,
    /// Why some fields can't be changed, by their IDs.
    pub locked: BTreeMap<String, String>,
}

/// A change of some fields of a story.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoryChange {
    pub id: IssueId,
    pub key: StoryKey,
    /// What the changed fields had when the user began, and nothing else.
    pub before: StoryValues,
    /// What they should have. The description is Markdown, or a document to
    /// put it back exactly.
    pub after: StoryValues,
    /// What others wrote meanwhile and the user wants to replace.
    pub replaces: StoryValues,
    /// The parts of the description that the user agreed to lose, as the text
    /// shows them.
    pub drops: Vec<String>,
    /// Only if all fields still are as before. An undo must not mix with what
    /// others wrote.
    pub exact: bool,
}

/// What became of a change.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    Saved(Box<SavedChange>),
    /// Nothing was sent: others changed the same.
    Conflict(Vec<Conflict>),
    /// Nothing was sent: these parts of the description would be gone, and
    /// perhaps a file with them.
    Drops(Vec<String>),
}

/// What Jira has after a change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedChange {
    /// Of the changed fields, right before the change.
    pub before: StoryValues,
    /// The same afterwards, in Jira's own version.
    pub now: StoryValues,
    /// The changed fields that Jira has otherwise than they were sent.
    pub differs: Vec<String>,
    /// Whether the description has changes of others too that came in meanwhile.
    pub is_merged: bool,
    /// What others wrote at the same moment and this change replaced.
    pub replaced: Vec<Replaced>,
    /// Whether there was no time or no way to look for that.
    pub is_unchecked: bool,
    /// The fields that Jira didn't take although it took others, and why.
    pub refused: Vec<(String, String)>,
}

/// A text of somebody else that is only in Jira's history now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// The ID of the field.
    pub field: String,
    pub who: String,
    pub text: String,
}

/// A field that others changed since the user began.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The ID of the field.
    pub field: String,
    /// What it has now.
    pub now: Value,
    /// The same to read; of a description only the parts in question.
    pub theirs: String,
    /// What the description had there when the user began, and what the user
    /// wrote. `None` for other fields.
    pub text: Option<(String, String)>,
}

/// What Jira has of a change whose answer got lost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Landed {
    /// Of the changed fields, as they are now.
    pub now: StoryValues,
    /// The IDs of the fields that have the change.
    pub there: Vec<String>,
    /// Those that are as before.
    pub missing: Vec<String>,
    /// Those that have something else.
    pub other: Vec<String>,
}

/// The value of an estimate, `null` for none.
pub fn estimate_value(points: Option<f32>) -> Value {
    // Through text: 0.1 would become 0.10000000149 otherwise.
    let points = points.and_then(|points| points.to_string().parse::<f64>().ok());
    json!(points)
}

impl OpenStory {
    /// What the form starts with.
    pub fn input(&self) -> StoryInput {
        let of_form = |id: &String| self.fields.iter().any(|field| field.id == *id);
        let fields = self.values.iter();
        let fields = fields.filter(|(id, value)| of_form(id) && !is_empty(value));
        StoryInput {
            project: self.project.clone(),
            kind: self.kind.clone(),
            title: self.title().into(),
            text: self.text.clone(),
            fields: fields
                .map(|(id, value)| (id.clone(), value.clone()))
                .collect(),
            estimate: self.estimate(),
            sprint: None,
        }
    }

    fn title(&self) -> &str {
        self.values.get(TITLE).and_then(Value::as_str).unwrap_or("")
    }

    fn estimate(&self) -> Option<f32> {
        let points = self.values.get(ESTIMATE)?.as_f64()?;
        points.to_string().parse().ok()
    }

    /// Whether the board has estimates.
    pub fn has_estimate(&self) -> bool {
        self.values.contains_key(ESTIMATE)
    }

    /// The fields that the user changed: how they were, and how they should be. A
    /// locked field is never one of them.
    pub fn changes(&self, input: &StoryInput) -> (StoryValues, StoryValues) {
        let mut after = StoryValues::new();
        if input.title.trim() != self.title().trim() {
            after.insert(TITLE.into(), json!(input.title.trim()));
        }
        if input.text != self.text {
            after.insert(TEXT.into(), json!(input.text));
        }
        if self.has_estimate() && input.estimate != self.estimate() {
            after.insert(ESTIMATE.into(), estimate_value(input.estimate));
        }
        for field in &self.fields {
            let (old, new) = (self.values.get(&field.id), input.fields.get(&field.id));
            let is_same = old == new || old.is_none_or(is_empty) && new.is_none_or(is_empty);
            if !is_same {
                let nothing = match old {
                    Some(Value::Array(_)) => json!([]),
                    _ => Value::Null,
                };
                after.insert(field.id.clone(), new.cloned().unwrap_or(nothing));
            }
        }
        after.retain(|id, _| !self.locked.contains_key(id));
        let old = |id: &String| self.values.get(id).cloned().unwrap_or_default();
        let before = after.keys().map(|id| (id.clone(), old(id)));
        (before.collect(), after)
    }

    /// How to call the field with this ID.
    pub fn name_of<'a>(&'a self, id: &'a str) -> &'a str {
        match id {
            TITLE => "Title",
            TEXT => "Description",
            ESTIMATE => "Estimate",
            id => {
                let field = self.fields.iter().find(|field| field.id == id);
                field.map_or(id, |field| &field.name)
            }
        }
    }

    /// A value of a short field to read.
    pub fn shown(&self, id: &str, value: &Value) -> String {
        let field = self.fields.iter().find(|field| field.id == id);
        let shown = match (field, value) {
            (_, Value::Null) => String::new(),
            (Some(field), value) => field.shown(value),
            (None, Value::String(text)) => text.clone(),
            (None, value) => value.as_f64().map_or(String::new(), |x| x.to_string()),
        };
        if shown.trim().is_empty() {
            "nothing".into()
        } else {
            shown
        }
    }
}

/// An edit that is open in a form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditPart {
    pub key: StoryKey,
    /// The page of the story in Jira, for what can't be changed here.
    pub url: String,
    /// Why some fields can't be changed, by their IDs.
    pub locked: BTreeMap<String, String>,
    /// Whether there is a change from before.
    pub is_changed: bool,
}

/// A change of a story that isn't in Jira yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsavedEdit {
    pub key: StoryKey,
    pub stage: EditStage,
}

/// How far such a change is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditStage {
    Writing,
    Saving,
    /// Jira's answer got lost, and nobody knows yet what it has.
    Unclear,
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
