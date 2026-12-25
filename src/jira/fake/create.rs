//! New stories in the small Jira.

use std::cell::Cell;
use std::collections::HashMap;

use jiff::SignedDuration;
use serde_json::{Value, json};

use super::data::{Data, Issue, param};
use super::writes::body;
use super::{Reply, Seen};

const PROJECT: &str = "/rest/api/3/issue/createmeta/PAY/issuetypes";

/// What a project wants for new stories.
#[derive(Clone)]
pub(crate) struct Forms {
    pub(crate) kinds: Vec<Value>,
    /// By the ID of the work type.
    pub(crate) fields: HashMap<&'static str, Vec<Value>>,
    /// Whether the search doesn't know new stories yet.
    pub(crate) hides_new: bool,
    /// How long a board doesn't know a new story, which Jira's documentation doesn't
    /// tell.
    pub(crate) board_lag: SignedDuration,
    /// The fields that the edit screen of a story shows.
    pub(crate) screen: Vec<Value>,
    /// So many answers still have the changelog without its newest entry.
    pub(crate) old_history: Cell<usize>,
    /// How many entries the changelogs have got.
    pub(super) entries: u64,
}

/// A field of a form.
pub(crate) fn field(id: &str, name: &str, required: bool, schema: &Value) -> Value {
    json!({"fieldId": id, "key": id, "name": name, "required": required,
           "hasDefaultValue": false, "schema": schema, "operations": ["set"]})
}

impl Forms {
    pub(super) fn new() -> Self {
        let kind = |id: &str, name: &str, subtask: bool, level: i64| json!({"id": id, "name": name, "subtask": subtask, "hierarchyLevel": level});
        let plain = || {
            vec![
                field(
                    "summary",
                    "Summary",
                    true,
                    &json!({"type": "string", "system": "summary"}),
                ),
                field(
                    "issuetype",
                    "Issue Type",
                    true,
                    &json!({"type": "issuetype"}),
                ),
                field("project", "Project", true, &json!({"type": "project"})),
                field(
                    "description",
                    "Description",
                    false,
                    &json!({"type": "string", "system": "description"}),
                ),
                field(
                    "labels",
                    "Labels",
                    false,
                    &json!({"type": "array", "items": "string", "system": "labels"}),
                ),
                field(
                    "parent",
                    "Parent",
                    false,
                    &json!({"type": "issuelink", "system": "parent"}),
                ),
            ]
        };
        Self {
            kinds: vec![
                kind("10000", "Epic", false, 1),
                kind("10004", "Bug", false, 0),
                kind("10001", "Story", false, 0),
                kind("10002", "Sub-task", true, -1),
            ],
            fields: HashMap::from([("10001", plain()), ("10004", plain())]),
            hides_new: false,
            board_lag: SignedDuration::from_secs(2),
            screen: super::edit::screen(),
            old_history: Cell::new(0),
            entries: 0,
        }
    }
}

impl Data {
    /// Adds a field to the form for stories.
    pub(crate) fn want(&mut self, field: Value) {
        let story = self.forms.fields.get_mut("10001");
        story.expect("the form").push(field);
    }

    /// Answers what is about new stories.
    pub(super) fn answer_new(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path();
        if let Some(part) = path.strip_prefix(PROJECT).filter(|_| seen.method == "GET") {
            return Some(match part.strip_prefix('/') {
                None => page("issueTypes", &self.forms.kinds, seen),
                Some(id) => match self.forms.fields.get(id) {
                    Some(fields) => page("fields", fields, seen),
                    None => Reply::error(404, "Issue type not found."),
                },
            });
        }
        let estimation = path.strip_prefix("/rest/agile/1.0/issue/");
        let estimation = estimation.and_then(|part| part.strip_suffix("/estimation"));
        match (seen.method.as_str(), path, estimation) {
            ("POST", "/rest/api/3/issue", _) => Some(self.make(|data| data.create(seen))),
            ("POST", "/rest/api/3/search/jql", _) => Some(self.search(seen)),
            ("PUT", _, Some(id)) => {
                let id = id.to_string();
                Some(self.make(|data| data.estimate(&id, seen)))
            }
            _ => None,
        }
    }

    fn create(&mut self, seen: &Seen) -> Reply {
        let body = match body(seen, &["fields", "properties"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        let given = body["fields"].as_object().expect("fields");
        let kind = given["issuetype"]["id"].as_str().unwrap_or_default();
        let Some(form) = self.forms.fields.get(kind) else {
            return wrong("issuetype", "Specify a valid issue type");
        };
        let form: HashMap<&str, &Value> = form
            .iter()
            .filter_map(|field| Some((field["fieldId"].as_str()?, field)))
            .collect();
        for (id, value) in given {
            let Some(field) = form.get(id.as_str()) else {
                return wrong(
                    id,
                    "Field cannot be set. It is not on the appropriate screen.",
                );
            };
            let custom = field["schema"]["custom"].as_str().unwrap_or_default();
            let is_long = id == "description" || custom.ends_with(":textarea");
            if is_long && value["type"] != "doc" {
                return wrong(id, "Operation value must be an Atlassian Document.");
            }
        }
        let lacks = |field: &&&Value| {
            let id = field["fieldId"].as_str().unwrap_or_default();
            field["required"] == true && field["hasDefaultValue"] != true && !given.contains_key(id)
        };
        if let Some(field) = form.values().find(lacks) {
            let id = field["fieldId"].as_str().expect("an ID");
            return wrong(id, "This is required.");
        }
        let numbers = self.issues.iter().map(|x| x.id);
        let number = numbers.max().unwrap_or(10_000) - 9_999;
        self.add(number, None);
        let issue = self.issues.last_mut().expect("the new one");
        for (id, value) in given {
            issue.fields[id] = value.clone();
        }
        issue.fields["issuetype"] = json!({"id": kind, "name": "Story", "subtask": false});
        let properties = body["properties"].as_array().into_iter().flatten();
        issue.properties = properties
            .map(|one| {
                (
                    one["key"].as_str().expect("a key").into(),
                    one["value"].clone(),
                )
            })
            .collect();
        Reply::json(201, &json!({"id": issue.id.to_string(), "key": issue.key}))
    }

    /// Of the general queries, only the one for stories of ours, which are those with
    /// properties.
    fn search(&self, seen: &Seen) -> Reply {
        let names = [
            "jql",
            "fields",
            "properties",
            "maxResults",
            "nextPageToken",
            "reconcileIssues",
        ];
        let body = match body(seen, &names) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if let Some(found) = self.searched(&body) {
            return self.search_page(&found.iter().collect::<Vec<_>>(), &body);
        }
        let jql = body["jql"].as_str().expect("a query");
        let start = "project = \"PAY\" AND creator = currentUser() AND created >= -";
        let minutes = jql.strip_prefix(start);
        let minutes = minutes.and_then(|rest| rest.strip_suffix("m ORDER BY created DESC"));
        let Some(minutes) = minutes.and_then(|x| x.parse::<i64>().ok()) else {
            return Reply::error(400, "The fake doesn't know this JQL.");
        };
        let oldest = self.clock.now() - SignedDuration::from_mins(minutes);
        let is_found =
            |x: &&Issue| !self.forms.hides_new && !x.properties.is_empty() && x.created >= oldest;
        let found: Vec<&Issue> = self.issues.iter().rev().filter(is_found).collect();
        self.search_page(&found, &body)
    }

    fn search_page(&self, found: &[&Issue], body: &Value) -> Reply {
        let start = body["nextPageToken"].as_str();
        let start = start.map_or(0, |x| x.parse::<usize>().expect("a token"));
        let shown = |x: &&Issue| {
            let id = x.id.to_string();
            json!({"id": id, "key": x.key, "properties": x.properties})
        };
        let issues: Vec<Value> = found
            .iter()
            .skip(start)
            .take(self.page)
            .map(shown)
            .collect();
        let end = start + issues.len();
        let mut page = json!({ "issues": issues });
        if end < found.len() {
            page["nextPageToken"] = json!(end.to_string());
        }
        Reply::json(200, &page)
    }

    /// Whether the board doesn't know this story yet.
    pub(super) fn is_too_new(&self, issue: &Issue) -> bool {
        let age = self.clock.now().duration_since(issue.created);
        !issue.properties.is_empty() && age < self.forms.board_lag
    }

    fn estimate(&mut self, id: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["value"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if param(seen, "boardId") != Some(self.board.to_string()) {
            return Reply::error(400, "A board is required.");
        }
        let field = self.estimation["field"]["fieldId"].as_str();
        let Some(field) = field.map(String::from) else {
            return Reply::error(400, "The board has no estimation.");
        };
        let value = body["value"].as_str().and_then(|x| x.parse::<f64>().ok());
        let (Some(value), Ok(id)) = (value, id.parse::<u64>()) else {
            return Reply::error(400, "Invalid estimate.");
        };
        let is_new = |x: &&Issue| x.id == id && self.is_too_new(x);
        if let Some(issue) = self.issues.iter().find(is_new) {
            return unknown_to_the_board(issue);
        }
        self.i_write(id - 10_000, &field, json!(value));
        Reply::json(200, &json!({"fieldId": field, "value": body["value"]}))
    }
}

pub(super) fn unknown_to_the_board(issue: &Issue) -> Reply {
    let key = &issue.key;
    let text = format!("Issue '{key}' does not exist on the board 'PAY board'");
    Reply::error(400, &text)
}

fn wrong(id: &str, text: &str) -> Reply {
    Reply::json(400, &json!({"errorMessages": [], "errors": {id: text}}))
}

fn page(name: &str, all: &[Value], seen: &Seen) -> Reply {
    let asked = |name| param(seen, name).and_then(|x| x.parse::<usize>().ok());
    let (start, most) = (
        asked("startAt").unwrap_or(0),
        asked("maxResults").unwrap_or(50),
    );
    // Jira takes no more, whatever was asked for.
    let most = most.min(3);
    let part: Vec<&Value> = all.iter().skip(start).take(most).collect();
    let page = json!({"startAt": start, "maxResults": most, "total": all.len(), name: part});
    Reply::json(200, &page)
}
