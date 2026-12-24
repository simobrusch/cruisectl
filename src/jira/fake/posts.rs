//! Comments and logged time that somebody writes in the small Jira.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::data::{Data, param};
use super::writes::body;
use super::{Reply, Seen};

const ME: &str = "alex-1";

#[derive(Clone)]
pub(crate) struct Posts {
    /// By the ID of the story.
    pub(crate) work: HashMap<u64, Vec<Value>>,
    pub(crate) configuration: Value,
    /// Whether the lists leave the properties out, even if they are asked for
    /// them. The documentation isn't clear about that.
    pub(crate) hides_properties: bool,
    /// Who sees a comment after a change, instead of those who should.
    pub(crate) limits_instead: Option<Value>,
    /// The people of the project.
    pub(crate) people: Vec<Value>,
    next: u64,
}

impl Posts {
    pub(super) fn new() -> Self {
        let person = |id: &str, name: &str| json!({"accountId": id, "displayName": name, "active": true, "accountType": "atlassian"});
        Self {
            work: HashMap::new(),
            configuration: json!({
                "timeTrackingEnabled": true,
                "timeTrackingConfiguration": {
                    "workingHoursPerDay": 7.5, "workingDaysPerWeek": 4,
                    "timeFormat": "pretty", "defaultUnit": "minute",
                },
            }),
            hides_properties: false,
            limits_instead: None,
            people: vec![person(ME, "Alex"), person("priya-1", "Priya")],
            next: 900,
        }
    }
}

/// A comment as Jira tells it.
pub(crate) fn comment(id: &str, author: &str, text: &str) -> Value {
    json!({
        "id": id,
        "author": {"accountId": author, "displayName": author},
        "created": "2026-12-22T10:00:00.000+0000",
        "body": doc(text),
    })
}

pub(crate) fn doc(text: &str) -> Value {
    json!({"type": "doc", "version": 1, "content": [
        {"type": "paragraph", "content": [{"type": "text", "text": text}]},
    ]})
}

pub(super) fn without_mark(entry: &Value, is_told: bool) -> Value {
    let mut entry = entry.clone();
    if !is_told && let Some(parts) = entry.as_object_mut() {
        parts.remove("properties");
    }
    entry
}

impl Data {
    /// Answers what is about writing comments and time.
    pub(super) fn answer_post(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path().strip_prefix("/rest/api/3/")?.to_string();
        let parts: Vec<&str> = path.split('/').collect();
        let method = seen.method.as_str();
        match (method, parts.as_slice()) {
            ("GET", ["configuration"]) => Some(Reply::json(200, &self.posts.configuration)),
            // Who is asked for a part of the list wants all of it.
            ("GET", ["user", "assignable", "search"]) => {
                let start = param(seen, "startAt")?.parse().expect("a number");
                let part: Vec<_> = self.posts.people.iter().skip(start).take(1).collect();
                Some(Reply::json(200, &json!(part)))
            }
            ("GET", ["comment", id, "properties", name]) => {
                let all = self.comments.values().flatten();
                Some(property(all, id, name))
            }
            ("GET", ["issue", _, "worklog", id, "properties", name]) => {
                Some(property(self.posts.work.values().flatten(), id, name))
            }
            ("GET", ["issue", key, "comment", id]) => {
                let found = self.comment_at(key, id);
                Some(found.map_or_else(gone, |x| Reply::json(200, &without_mark(x, false))))
            }
            ("GET", ["issue", key, "worklog"]) => Some(self.work_of(key, seen)),
            ("POST", ["issue", key, "comment"]) => Some(self.make(|x| x.add_comment(key, seen))),
            ("PUT", ["issue", key, "comment", id]) => {
                Some(self.make(|x| x.change_comment(key, id, seen)))
            }
            ("POST", ["issue", key, "worklog"]) => Some(self.make(|x| x.add_work(key, seen))),
            _ => None,
        }
    }

    fn id_of(&self, key: &str) -> Option<u64> {
        let mut issues = self.issues.iter();
        issues.find(|issue| issue.key == key).map(|issue| issue.id)
    }

    fn comment_at(&mut self, key: &str, id: &str) -> Option<&mut Value> {
        let issue = self.id_of(key)?;
        let mut all = self.comments.get_mut(&issue)?.iter_mut();
        all.find(|comment| comment["id"] == id)
    }

    fn add_comment(&mut self, key: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["body", "visibility", "properties"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if body["body"]["type"] != "doc" {
            return Reply::error(400, "Comment body is not valid!");
        }
        let Some(entry) = self.new_entry(&["ADD_COMMENTS"], &body) else {
            return Reply::error(
                400,
                "You do not have the permission to comment on this issue.",
            );
        };
        let mut entry = entry;
        if let Some(limits) = self.posts.limits_instead.clone() {
            entry["visibility"] = limits;
        }
        self.added(key, entry, |data, issue| {
            data.comments.entry(issue).or_default()
        })
    }

    fn change_comment(&mut self, key: &str, id: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["body", "visibility", "properties"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        let may = !self.denied.contains(&"EDIT_OWN_COMMENTS");
        let limits = self.posts.limits_instead.clone();
        let Some(comment) = self.comment_at(key, id) else {
            return gone();
        };
        if !may || comment["author"]["accountId"] != ME {
            return Reply::error(400, "You do not have permission to edit this comment.");
        }
        comment["body"] = body["body"].clone();
        set_properties(comment, &body["properties"]);
        if let Some(limits) = limits {
            comment["visibility"] = limits;
        }
        Reply::json(200, &without_mark(comment, false))
    }

    fn add_work(&mut self, key: &str, seen: &Seen) -> Reply {
        let names = ["started", "timeSpentSeconds", "comment", "properties"];
        let body = match body(seen, &names) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if self.posts.configuration["timeTrackingEnabled"] == false {
            return Reply::error(400, "Time tracking is not enabled.");
        }
        // Jira's parser wants exactly this form.
        let started = body["started"].as_str().unwrap_or_default();
        let is_right = started.len() == "2026-12-22T14:05:00.000+0100".len()
            && jiff::Timestamp::strptime("%Y-%m-%dT%H:%M:%S%.f%z", started).is_ok();
        if !is_right || body["timeSpentSeconds"].as_u64().is_none_or(|x| x < 60) {
            return Reply::error(400, "Worklog must not be null.");
        }
        let Some(entry) = self.new_entry(&["WORK_ON_ISSUES"], &body) else {
            return Reply::error(400, "You do not have the permission to log work.");
        };
        self.added(key, entry, |data, issue| {
            data.posts.work.entry(issue).or_default()
        })
    }

    /// `None` if the user lacks one of these rights.
    fn new_entry(&mut self, rights: &[&'static str], body: &Value) -> Option<Value> {
        if rights.iter().any(|right| self.denied.contains(right)) {
            return None;
        }
        self.posts.next += 1;
        let mut entry = body.clone();
        entry["id"] = json!(self.posts.next.to_string());
        entry["author"] = json!({"accountId": ME, "displayName": "Alex"});
        entry["created"] = json!(self.clock.now().to_string());
        Some(entry)
    }

    fn added(
        &mut self,
        key: &str,
        entry: Value,
        list: impl FnOnce(&mut Self, u64) -> &mut Vec<Value>,
    ) -> Reply {
        let Some(issue) = self.id_of(key) else {
            return gone();
        };
        let shown = without_mark(&entry, false);
        list(self, issue).push(entry);
        Reply::json(201, &shown)
    }

    fn work_of(&self, key: &str, seen: &Seen) -> Reply {
        let Some(issue) = self.id_of(key) else {
            return gone();
        };
        let number = |name| param(seen, name).and_then(|x| x.parse::<i64>().ok());
        let (after, before) = (number("startedAfter"), number("startedBefore"));
        let is_asked = |entry: &&Value| {
            let started = entry["started"].as_str().expect("a time");
            let at = jiff::Timestamp::strptime("%Y-%m-%dT%H:%M:%S%.f%z", started);
            let at = at.expect("a time").as_millisecond();
            after.is_none_or(|after| at >= after) && before.is_none_or(|before| at < before)
        };
        let is_told = param(seen, "expand").as_deref() == Some("properties");
        let is_told = is_told && !self.posts.hides_properties;
        let all = self.posts.work.get(&issue).into_iter().flatten();
        let all: Vec<_> = all
            .filter(is_asked)
            .map(|x| without_mark(x, is_told))
            .collect();
        Reply::json(
            200,
            &json!({"startAt": 0, "maxResults": 5000, "total": all.len(), "worklogs": all}),
        )
    }
}

/// The others stay. This is a guess: the documentation doesn't say it.
fn set_properties(entry: &mut Value, new: &Value) {
    let list = |x: &Value| x.as_array().cloned().unwrap_or_default();
    let new = list(new);
    let is_old = |x: &Value| new.iter().any(|one| one["key"] == x["key"]);
    let kept = list(&entry["properties"]).into_iter();
    let kept = kept.filter(|x| !is_old(x));
    entry["properties"] = kept.chain(new.clone()).collect();
}

fn property<'a>(all: impl Iterator<Item = &'a Value>, id: &str, name: &str) -> Reply {
    let mut all = all.filter(|entry| entry["id"] == id);
    let properties = all.next().and_then(|entry| entry["properties"].as_array());
    let mut properties = properties.into_iter().flatten();
    let found = properties.find(|x| x["key"] == name);
    found.map_or_else(gone, |found| Reply::json(200, found))
}

fn gone() -> Reply {
    Reply::error(
        404,
        "It does not exist, or you do not have permission to see it.",
    )
}
