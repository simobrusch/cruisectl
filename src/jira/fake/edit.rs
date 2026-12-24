//! Changes of the fields of a story in the small Jira.

use serde_json::{Map, Value, json};

use super::create::field;
use super::data::{Data, Issue, param, shown};
use super::writes::body;
use super::{Reply, Seen};

const ISSUE: &str = "/rest/api/3/issue/";
const NOT_THERE: &str = "Issue does not exist or you do not have permission to see it.";
/// The user of the login.
const ME: (&str, &str) = ("alex-1", "Alex");
const LENA: (&str, &str) = ("lena-2", "Lena");
/// Jira refuses longer titles.
const LONGEST_TITLE: usize = 255;

/// The fields on the edit screen of a story.
pub(super) fn screen() -> Vec<Value> {
    let mut priority = field("priority", "Priority", false, &json!({"type": "priority"}));
    priority["allowedValues"] = json!([
        {"id": "2", "name": "High"}, {"id": "3", "name": "Medium"}, {"id": "4", "name": "Low"},
    ]);
    let mut labels = json!({"type": "array", "items": "string", "system": "labels"});
    labels = field("labels", "Labels", false, &labels);
    labels["operations"] = json!(["add", "set", "remove"]);
    let plain = |id: &str, name: &str, required, kind: &str| {
        field(id, name, required, &json!({"type": kind, "system": id}))
    };
    vec![
        plain("summary", "Summary", true, "string"),
        plain("description", "Description", false, "string"),
        plain("parent", "Parent", false, "issuelink"),
        plain("assignee", "Assignee", false, "user"),
        field(
            "customfield_10016",
            "Points",
            false,
            &json!({"type": "number"}),
        ),
        labels,
        priority,
    ]
}

impl Data {
    /// Takes a field off the edit screen.
    pub(crate) fn hide(&mut self, id: &str) {
        self.forms.screen.retain(|field| field["fieldId"] != id);
    }

    /// Somebody writes a field, which the changelog keeps with the old value.
    pub(crate) fn write_as(&mut self, who: (&str, &str), number: u64, field: &str, value: Value) {
        self.forms.entries += 1;
        let entry = self.forms.entries;
        let now = self.clock.now();
        let issue = self.issue(number);
        let old = issue.fields[field].take();
        let item = json!({
            "field": field, "fieldId": field,
            "fromString": as_text(&old), "toString": as_text(&value),
        });
        issue.fields[field] = value;
        issue.updated = now;
        // The newest comes first.
        let entry = json!({
            "id": (900 + entry).to_string(), "created": now.to_string(), "items": [item],
            "author": {"accountId": who.0, "displayName": who.1},
        });
        issue.history.insert(0, entry);
    }

    /// Lena, a colleague, writes a field.
    pub(crate) fn lena_writes(&mut self, number: u64, field: &str, value: Value) {
        self.write_as(LENA, number, field, value);
    }

    pub(super) fn answer_edit(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path();
        if path == "/rest/api/3/user/assignable/search" {
            let person = |(id, name): (&str, &str)| json!({"accountId": id, "displayName": name});
            return Some(Reply::json(200, &json!([ME, LENA].map(person))));
        }
        let part = path.strip_prefix(ISSUE)?.to_string();
        match (&*seen.method, part.strip_suffix("/editmeta")) {
            ("GET", Some(name)) if !name.contains('/') => {
                if self.number_of(name).is_none() {
                    return Some(Reply::error(404, NOT_THERE));
                }
                let can_edit = !self.denied.contains(&"EDIT_ISSUES");
                let screen = self.forms.screen.iter().filter(|_| can_edit);
                let name = |field: &Value| field["fieldId"].as_str().expect("an ID").to_string();
                let fields = screen.map(|field| (name(field), field.clone()));
                let fields: Map<String, Value> = fields.collect();
                Some(Reply::json(200, &json!({ "fields": fields })))
            }
            ("PUT", None) if !part.contains('/') => Some(self.make(|data| data.edit(&part, seen))),
            _ => None,
        }
    }

    fn number_of(&self, name: &str) -> Option<u64> {
        let is_it = |x: &&Issue| x.id.to_string() == name || x.key.eq_ignore_ascii_case(name);
        Some(self.issues.iter().find(is_it)?.id - 10_000)
    }

    fn edit(&mut self, name: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["fields", "update"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        let Some(number) = self.number_of(name) else {
            return Reply::error(404, NOT_THERE);
        };
        if self.denied.contains(&"EDIT_ISSUES") {
            return Reply::error(403, "You do not have permission to edit issues.");
        }
        let written = match self.written(number, &body) {
            Ok(written) => written,
            Err((id, text)) => {
                return Reply::json(400, &json!({"errorMessages": [], "errors": {id: text}}));
            }
        };
        for (id, value) in written {
            if self.issue(number).fields[&id] != value {
                self.write_as(ME, number, &id, value);
            }
        }
        if param(seen, "returnIssue").as_deref() != Some("true") {
            return Reply::text(204, "");
        }
        let all = self.issue(number).fields.as_object().expect("fields");
        let all: Vec<&str> = all.keys().map(String::as_str).collect();
        let all = all.join(",");
        Reply::json(200, &shown(self.issue(number), &all))
    }

    /// The new values, or which field is wrong and why. Then nothing is written.
    fn written(
        &mut self,
        number: u64,
        body: &Value,
    ) -> Result<Vec<(String, Value)>, (String, String)> {
        let part = |name: &str| body[name].as_object().cloned().unwrap_or_default();
        let (fields, update) = (part("fields"), part("update"));
        let mut written = Vec::new();
        for id in fields.keys().chain(update.keys()) {
            let is_shown = self
                .forms
                .screen
                .iter()
                .any(|field| field["fieldId"] == **id);
            if !is_shown || fields.contains_key(id) && update.contains_key(id) {
                let text = "Field cannot be set. It is not on the appropriate screen, or unknown.";
                return Err((id.clone(), text.into()));
            }
        }
        for (id, value) in fields {
            let value = stored(&id, &value).map_err(|text| (id.clone(), text))?;
            written.push((id, value));
        }
        for (id, changes) in update {
            let now = self.issue(number).fields[&id].clone();
            let value = updated(&id, &now, &changes).map_err(|text| (id.clone(), text))?;
            written.push((id, value));
        }
        Ok(written)
    }
}

fn updated(id: &str, now: &Value, changes: &Value) -> Result<Value, String> {
    let changes = changes.as_array().ok_or("A list is required.")?;
    if id == "parent" {
        let is_removal = *changes == [json!({"set": {"none": true}})];
        return if is_removal {
            Ok(Value::Null)
        } else {
            Err("Unknown operation.".into())
        };
    }
    let mut all = now.as_array().cloned().unwrap_or_default();
    for change in changes {
        if let Some(label) = change.get("add") {
            if !all.contains(label) {
                all.push(label.clone());
            }
        } else if let Some(label) = change.get("remove") {
            all.retain(|one| one != label);
        } else {
            return Err("Unknown operation.".into());
        }
    }
    Ok(json!(all))
}

/// The value as Jira keeps it, which isn't always what it got.
fn stored(id: &str, value: &Value) -> Result<Value, String> {
    let named = |name: &str, all: &[(&str, &str)]| {
        let found = all.iter().find(|(via, _)| value[name] == *via);
        let (via, label) = found.ok_or("This doesn't exist.")?;
        Ok::<_, String>((via.to_string(), label.to_string()))
    };
    match id {
        "summary" => match value.as_str().map(str::trim) {
            Some(title) if title.is_empty() || title.contains('\n') => {
                Err("You must specify a summary of the issue.".into())
            }
            Some(title) if title.chars().count() > LONGEST_TITLE => {
                Err("Summary can't exceed 255 characters.".into())
            }
            Some(title) => Ok(json!(title)),
            None => Err("Operation value must be a string".into()),
        },
        _ if value.is_null() => Ok(Value::Null),
        "description" if value["type"] == "doc" && value["version"] == 1 => {
            Ok(own_version(value.clone()))
        }
        "description" => Err("Operation value must be an Atlassian Document".into()),
        "priority" => {
            let (id, name) = named("id", &[("2", "High"), ("3", "Medium"), ("4", "Low")])?;
            Ok(json!({"id": id, "name": name}))
        }
        "assignee" => {
            let (id, name) = named("accountId", &[ME, LENA, ("kim-3", "Kim")])?;
            Ok(json!({"accountId": id, "displayName": name}))
        }
        "parent" => match value["key"].as_str() {
            Some(key) => Ok(json!({"id": "1", "key": key, "fields": {"summary": "An epic"}})),
            None => Err("Could not find issue by id or key.".into()),
        },
        _ if value.is_number() => Ok(value.clone()),
        _ => Err("Operation value must be a number".into()),
    }
}

/// Jira gives the blocks IDs.
fn own_version(mut document: Value) -> Value {
    let blocks = document["content"].as_array_mut().into_iter().flatten();
    for (number, block) in (1..).zip(blocks) {
        if block["attrs"]["localId"].is_null() {
            block["attrs"]["localId"] = json!(format!("block-{number}"));
        }
    }
    document
}

/// The value in a changelog. A description is there as text without its format.
fn as_text(value: &Value) -> Value {
    let named = ["name", "displayName", "key"].iter();
    let name = named
        .map(|name| &value[*name])
        .find(|name| name.is_string());
    match value {
        Value::Null => Value::Null,
        Value::Object(_) if value["type"] == "doc" => json!(words(value)),
        Value::Object(_) => name.cloned().unwrap_or_default(),
        Value::Array(all) => {
            let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
            json!(all.join(" "))
        }
        Value::String(_) => value.clone(),
        other => json!(other.to_string()),
    }
}

fn words(node: &Value) -> String {
    let children = node["content"].as_array().into_iter().flatten();
    let parts: Vec<String> = children.map(words).collect();
    let between = if node["type"] == "doc" { "\n\n" } else { "" };
    node["text"].as_str().unwrap_or_default().to_string() + &parts.join(between)
}
