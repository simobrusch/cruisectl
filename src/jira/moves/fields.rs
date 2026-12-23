//! What Jira wants to know before it moves a story.

use serde_json::{Map, Value, json};

use crate::domain::{Choice, FieldAnswer, FieldAsk};
use crate::jira::wire::text;
use crate::ports::PortError;

pub(super) struct Field {
    pub id: String,
    pub is_required: bool,
    name: String,
    kind: Kind,
    has_default: bool,
}

enum Kind {
    Text,
    /// Jira takes it as a document.
    LongText,
    Number,
    Choice(Vec<Choice>),
    /// Such as a date or a person.
    Other,
}

/// The fields on the screen of a way.
pub(super) fn fields(fields: &Value) -> Vec<Field> {
    let fields = fields.as_object().into_iter().flatten();
    let field = |(id, field): (&String, &Value)| Field {
        id: id.clone(),
        is_required: field["required"] == true,
        name: text(&field["name"]).unwrap_or_else(|| "a field".into()),
        kind: kind(id, field),
        has_default: field["hasDefaultValue"] == true,
    };
    fields.map(field).collect()
}

/// The ID becomes a part of a query that separates fields by commas.
pub(super) fn is_field_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
}

fn kind(id: &str, field: &Value) -> Kind {
    let schema = &field["schema"];
    let custom = schema["custom"].as_str().unwrap_or_default();
    match schema["type"].as_str().unwrap_or_default() {
        "option" | "priority" | "resolution" | "version" | "component" | "securitylevel" => {
            let options = options(&field["allowedValues"]);
            // Without options there is nothing to choose.
            if options.is_empty() {
                Kind::Other
            } else {
                Kind::Choice(options)
            }
        }
        "number" => Kind::Number,
        "string" if field["allowedValues"].is_array() => Kind::Other,
        "string" if custom.ends_with(":textarea") => Kind::LongText,
        "string" if ["description", "environment"].contains(&id) => Kind::LongText,
        "string" => Kind::Text,
        _ => Kind::Other,
    }
}

pub(in crate::jira) fn options(allowed: &Value) -> Vec<Choice> {
    let allowed = allowed.as_array().into_iter().flatten();
    let allowed = allowed.filter(|option| option["disabled"] != true);
    let options = allowed.filter_map(|option| {
        let via = text(&option["id"])?;
        let label = text(&option["value"]).or_else(|| text(&option["name"]));
        Some(Choice {
            label: label.unwrap_or_else(|| via.clone()),
            via,
        })
    });
    options.collect()
}

/// The values to send. A required field without an answer is asked for, unless
/// the story has a value already, which then stays.
pub(super) fn fill(
    fields: &[Field],
    answers: &[FieldAnswer],
    story: &Value,
) -> Result<Map<String, Value>, PortError> {
    let mut values = Map::new();
    let mut missing: Vec<&Field> = Vec::new();
    for field in fields {
        let answer = answers.iter().find(|answer| answer.id == field.id);
        let answer = answer.map(|answer| answer.value.trim());
        match answer.filter(|answer| !answer.is_empty()) {
            Some(answer) => match field.value(answer)? {
                Some(value) => {
                    values.insert(field.id.clone(), value);
                }
                None => missing.push(field),
            },
            None if field.is_required && !has_value(&story[&field.id]) => missing.push(field),
            None => {}
        }
    }
    ask(&missing).map(|()| values)
}

fn has_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(list) => !list.is_empty(),
        _ => true,
    }
}

fn ask(missing: &[&Field]) -> Result<(), PortError> {
    let is_other = |field: &&&Field| matches!(field.kind, Kind::Other);
    // With a default, Jira may know what to do. If not, it says so.
    let others = missing.iter().filter(is_other).filter(|x| !x.has_default);
    let others: Vec<&str> = others.map(|field| field.name.as_str()).collect();
    if !others.is_empty() {
        return Err(PortError::Refused(format!(
            "Jira needs {} for this, which can't be filled in here. \
             Press o to open the story in your browser.",
            others.join(", ")
        )));
    }
    let asks = missing.iter().filter(|field| !is_other(field));
    let asks: Vec<FieldAsk> = asks.map(|field| field.ask()).collect();
    if asks.is_empty() {
        return Ok(());
    }
    Err(PortError::NeedsFields(asks))
}

impl Field {
    fn ask(&self) -> FieldAsk {
        FieldAsk {
            id: self.id.clone(),
            name: self.name.clone(),
            options: match &self.kind {
                Kind::Choice(options) => options.clone(),
                _ => Vec::new(),
            },
        }
    }

    /// The answer as Jira wants it. `None` if it's no longer an option.
    fn value(&self, answer: &str) -> Result<Option<Value>, PortError> {
        Ok(match &self.kind {
            Kind::Text => Some(json!(answer)),
            Kind::LongText => Some(document(answer)),
            Kind::Number => {
                let number = answer.parse::<f64>().ok().filter(|x| x.is_finite());
                let number = number.ok_or_else(|| {
                    let text = format!("{} has to be a number, such as 2.5.", self.name);
                    PortError::Refused(text)
                })?;
                Some(json!(number))
            }
            Kind::Choice(options) => {
                let mut options = options.iter();
                let option = options.find(|option| option.via == answer);
                option.map(|option| json!({ "id": option.via }))
            }
            Kind::Other => None,
        })
    }
}

/// Plain text in the format of Jira's long texts, a paragraph for each line.
fn document(text: &str) -> Value {
    let paragraph = |line: &str| {
        let text = json!({"type": "text", "text": line});
        // An empty text isn't allowed.
        let content = if line.is_empty() {
            json!([])
        } else {
            json!([text])
        };
        json!({"type": "paragraph", "content": content})
    };
    let content: Vec<Value> = text.lines().map(paragraph).collect();
    json!({"type": "doc", "version": 1, "content": content})
}
