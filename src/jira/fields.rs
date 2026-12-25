//! What Jira wants to know about a new story.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::adf;
use super::moves::options;
use super::wire::{number, text};
use crate::domain::{Choice, FormField, FormKind, NewStory, is_empty};
use crate::ports::PortError;

pub(super) const REPORTER: &str = "reporter";
const DESCRIPTION: &str = "description";
/// These are always sent, so nobody has to be asked.
const OWN: [&str; 4] = ["project", "issuetype", "summary", DESCRIPTION];
/// Offered even though Jira doesn't need them.
const WELCOME: [&str; 2] = ["labels", "parent"];

/// A work type.
#[derive(Clone, Debug)]
pub(super) struct Kind {
    pub id: String,
    pub name: String,
}

/// Those that can stand in a backlog: no epics, no sub-tasks.
pub(super) fn kinds(found: &[Value]) -> Vec<Kind> {
    let of_a_story = |kind: &&Value| {
        kind["subtask"] != true && kind["hierarchyLevel"].as_i64().unwrap_or_default() == 0
    };
    let kinds = found.iter().filter(of_a_story).filter_map(|kind| {
        Some(Kind {
            // It becomes a part of an address.
            id: number(&kind["id"])?.to_string(),
            name: text(&kind["name"])?,
        })
    });
    kinds.collect()
}

/// The fields of one work type, as Jira tells them.
pub(super) struct Fields(Vec<Field>);

struct Field {
    id: String,
    name: String,
    /// Whether Jira refuses a story without it. Its default counts as a value.
    is_required: bool,
    default: Value,
    /// `None` if it can't be filled in here.
    kind: Option<FormKind>,
}

impl Fields {
    pub fn new(found: &[Value]) -> Self {
        Self(found.iter().filter_map(Field::new).collect())
    }

    /// Whether someone has to be picked for a field.
    pub fn wants_people(&self) -> bool {
        let mut asked = self.0.iter().filter(|field| field.has_to_be_asked());
        asked.any(|field| matches!(field.kind, Some(FormKind::Person(_))))
    }

    /// The fields to show, and the names of those that stop the story.
    pub fn to_fill_in(&self, people: &[Choice]) -> (Vec<FormField>, Vec<String>) {
        let (mut shown, mut cannot) = (Vec::new(), Vec::new());
        for field in &self.0 {
            let is_required = field.has_to_be_asked();
            let is_welcome = WELCOME.contains(&&*field.id);
            if !is_required && !is_welcome {
                continue;
            }
            let kind = field.kind.clone().map(|kind| match kind {
                FormKind::Person(_) => FormKind::Person(people.to_vec()),
                kind => kind,
            });
            let is_someone = !matches!(&kind, Some(FormKind::Person(people)) if people.is_empty());
            match kind.filter(|_| is_someone) {
                Some(kind) => shown.push(FormField {
                    id: field.id.clone(),
                    name: field.name.clone(),
                    kind,
                    is_required,
                }),
                None if is_required => cannot.push(field.name.clone()),
                None => {}
            }
        }
        (shown, cannot)
    }

    /// Jira's own text for a new description, as Markdown.
    pub fn default_text(&self) -> Option<String> {
        let description = self.find(DESCRIPTION)?;
        let text = match &description.default {
            Value::String(text) => text.clone(),
            document => adf::open(document).ok()?.text().to_string(),
        };
        (!text.trim().is_empty()).then_some(text)
    }

    fn find(&self, id: &str) -> Option<&Field> {
        self.0.iter().find(|field| field.id == id)
    }

    /// The value for the field with the estimate, if Jira takes it with a new story.
    pub fn estimate(&self, id: &str, points: f32) -> Option<(String, Value)> {
        let field = self.find(id)?;
        let is_number = matches!(field.kind, Some(FormKind::Number));
        // Through text: 0.1 would become 0.10000000149 otherwise.
        let points: f64 = points.to_string().parse().ok()?;
        is_number.then(|| (field.id.clone(), json!(points)))
    }

    /// The fields to send, and the names of those that this work type lacks.
    pub fn fill(
        &self,
        story: &NewStory,
        kind: &Kind,
        me: &str,
        estimate: Option<(String, Value)>,
    ) -> Result<(Map<String, Value>, Vec<String>), PortError> {
        let mut values = Map::from_iter([
            ("project".to_string(), json!({"key": story.project})),
            ("issuetype".to_string(), json!({"id": kind.id})),
            ("summary".to_string(), json!(story.title.trim())),
        ]);
        if self.find(DESCRIPTION).is_some() {
            let document = adf::from_markdown(&story.text);
            values.insert(DESCRIPTION.into(), document);
        } else if !story.text.trim().is_empty() {
            return Err(PortError::Refused(format!(
                "A {} has no description in Jira, so its text can't be saved there. \
                 Pick another work type, or remove the text.",
                kind.name
            )));
        }
        let left_out = self.fill_others(&story.fields, &mut values);
        values.extend(estimate);
        let reporter = self.find(REPORTER);
        if reporter.is_some_and(|field| field.is_required && !field.has_default()) {
            let me = json!({ "accountId": me });
            values.entry(REPORTER).or_insert(me);
        }
        let missing = self.0.iter().filter(|field| field.has_to_be_asked());
        let missing = missing.filter(|field| !values.contains_key(&field.id));
        let missing: Vec<&str> = missing.map(|field| field.name.as_str()).collect();
        if missing.is_empty() {
            return Ok((values, left_out));
        }
        Err(PortError::Refused(format!(
            "Jira wants {} for a {}. Fill it in first.",
            missing.join(", "),
            kind.name
        )))
    }

    fn fill_others(
        &self,
        given: &BTreeMap<String, Value>,
        values: &mut Map<String, Value>,
    ) -> Vec<String> {
        let mut left_out = Vec::new();
        for (id, value) in given.iter().filter(|(_, value)| !is_empty(value)) {
            if OWN.contains(&id.as_str()) {
                continue;
            }
            let Some(field) = self.find(id) else {
                left_out.push(id.clone());
                continue;
            };
            let value = match (&field.kind, value) {
                (Some(FormKind::LongText), Value::String(text)) => adf::from_markdown(text),
                _ => value.clone(),
            };
            values.insert(id.clone(), value);
        }
        left_out
    }
}

impl Field {
    fn new(found: &Value) -> Option<Self> {
        let id = text(&found["fieldId"]).or_else(|| text(&found["key"]))?;
        let default = if found["hasDefaultValue"] == true {
            match &found["defaultValue"] {
                // Jira has one, but doesn't tell which.
                Value::Null => json!(true),
                default => default.clone(),
            }
        } else {
            Value::Null
        };
        Some(Self {
            name: text(&found["name"]).unwrap_or_else(|| id.clone()),
            is_required: found["required"] == true,
            default,
            kind: kind(&id, found),
            id,
        })
    }

    fn has_default(&self) -> bool {
        !self.default.is_null()
    }

    /// Whether Jira needs an answer that only the user has.
    fn has_to_be_asked(&self) -> bool {
        let is_known = OWN.contains(&&*self.id) || self.id == REPORTER;
        self.is_required && !self.has_default() && !is_known
    }
}

/// How to fill in a field. `None` if there is no way here.
pub(super) fn kind(id: &str, field: &Value) -> Option<FormKind> {
    let schema = &field["schema"];
    let custom = schema["custom"].as_str().unwrap_or_default();
    let name = |text: &str| custom.rsplit(':').next() == Some(text);
    let is_plain = custom.is_empty();
    let allowed = || Some(options(&field["allowedValues"])).filter(|all| !all.is_empty());
    match schema["type"].as_str()? {
        "string" if name("textarea") || id == "environment" => Some(FormKind::LongText),
        "string" if is_plain || name("textfield") || name("url") => Some(FormKind::Text),
        "number" => Some(FormKind::Number),
        "date" => Some(FormKind::Date),
        "priority" | "option" | "version" | "component" => allowed().map(FormKind::One),
        "array" if id == "labels" || name("labels") => Some(FormKind::Labels),
        "array" => match schema["items"].as_str()? {
            "option" | "component" | "version" => allowed().map(FormKind::Many),
            _ => None,
        },
        "user" => Some(FormKind::Person(Vec::new())),
        "issuelink" if id == "parent" => Some(FormKind::Parent),
        _ => None,
    }
}
