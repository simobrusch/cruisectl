//! Sprints of the small Jira, and the search for what is in them.

use jiff::Timestamp;
use serde_json::{Value, json};

use super::data::{Data, Issue};
use super::writes::body;
use super::{Reply, Seen};

impl Data {
    /// Answers what is about a sprint itself.
    pub(super) fn answer_sprint(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path().strip_prefix("/rest/agile/1.0/")?;
        let parts: Vec<&str> = path.split('/').collect();
        match (seen.method.as_str(), parts.as_slice()) {
            ("POST", ["sprint"]) => Some(self.make(|data| data.create_sprint(seen))),
            ("GET", ["sprint", id]) => Some(match self.sprints.iter().find(|x| is(x, id)) {
                Some(sprint) => Reply::json(200, sprint),
                None => Reply::error(404, "Sprint does not exist."),
            }),
            ("POST", ["sprint", id]) => {
                let id = id.to_string();
                Some(self.make(|data| data.change_sprint(&id, seen)))
            }
            ("POST", ["backlog", "issue"]) => Some(self.make(|data| data.drop_from_sprints(seen))),
            _ => None,
        }
    }

    fn create_sprint(&mut self, seen: &Seen) -> Reply {
        let body = match body(seen, &["name", "originBoardId", "goal"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if body["originBoardId"] != self.board {
            return Reply::error(404, "Board does not exist.");
        }
        let ids = self.sprints.iter().filter_map(|x| x["id"].as_u64());
        let mut sprint = body;
        sprint["id"] = json!(ids.max().unwrap_or_default() + 1);
        sprint["state"] = json!("future");
        self.sprints.push(sprint.clone());
        Reply::json(201, &sprint)
    }

    fn change_sprint(&mut self, id: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["state", "startDate", "endDate", "goal"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        if self.denied.contains(&"MANAGE_SPRINTS_PERMISSION") {
            return Reply::error(403, "You need the manage sprints permission.");
        }
        let Some(sprint) = self.sprints.iter_mut().find(|x| is(x, id)) else {
            return Reply::error(404, "Sprint does not exist.");
        };
        let time = |name: &str| {
            body[name]
                .as_str()
                .and_then(|x| x.parse::<Timestamp>().ok())
        };
        let is_right = match (sprint["state"].as_str(), body["state"].as_str()) {
            (Some("future"), Some("active")) => {
                let dates = time("startDate").zip(time("endDate"));
                dates.is_some_and(|(starts, ends)| starts < ends)
            }
            (Some("active"), Some("closed")) => true,
            _ => false,
        };
        if !is_right {
            return Reply::error(400, "This change of the sprint isn't possible.");
        }
        for (name, value) in body.as_object().into_iter().flatten() {
            sprint[name] = value.clone();
        }
        Reply::json(200, sprint)
    }

    /// Takes stories of any board out of their sprints.
    fn drop_from_sprints(&mut self, seen: &Seen) -> Reply {
        let body = match body(seen, &["issues"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        let ids = body["issues"].as_array().into_iter().flatten();
        let ids = ids.filter_map(|id| id.as_str()?.parse().ok());
        let ids: Vec<u64> = ids.collect();
        if ids.is_empty() || ids.len() > 50 {
            return Reply::error(400, "Between 1 and 50 issues can be moved at once.");
        }
        if self.leave(&ids, None) {
            return Reply::error(400, "Some issues are locked.");
        }
        Reply::text(204, "")
    }

    /// The issues for a query about sprints or parents, `None` for any other one.
    pub(super) fn searched(&self, body: &Value) -> Option<Vec<Issue>> {
        let jql = body["jql"].as_str()?;
        let named = body["reconcileIssues"].as_array().into_iter().flatten();
        let named: Vec<u64> = named.filter_map(Value::as_u64).collect();
        assert!(named.len() <= 50, "too many issues to reconcile");
        let all: Vec<Issue> = match &self.lagging {
            None => self.issues.clone(),
            Some(old) => {
                let old = old.iter().filter(|x| !named.contains(&x.id));
                let new = self.issues.iter().filter(|x| named.contains(&x.id));
                old.chain(new).cloned().collect()
            }
        };
        if let Some(parents) = jql.strip_prefix("parent in ") {
            let parents = numbers(parents)?;
            let parent = |x: &Issue| x.fields["parent"]["id"].as_str()?.parse::<u64>().ok();
            let is_child = |x: &Issue| parent(x).is_some_and(|id| parents.contains(&id));
            return Some(all.into_iter().filter(is_child).collect());
        }
        let rest = jql.strip_prefix("sprint = ")?;
        let (sprint, ids) = match rest.split_once(" AND id in ") {
            Some((sprint, ids)) => (sprint, Some(numbers(ids)?)),
            None => (rest, None),
        };
        let sprint = Some(sprint.parse::<u64>().ok()?);
        // Jira knows no sprint of the sub-tasks in a team-managed project.
        let is_known = |x: &Issue| self.kind != "simple" || !is_sub_task(x);
        let is_asked = |x: &Issue| ids.as_ref().is_none_or(|ids| ids.contains(&x.id));
        let is_found = |x: &Issue| x.sprint == sprint && is_known(x) && is_asked(x);
        Some(all.into_iter().filter(is_found).collect())
    }

    /// Adds a story of a project that the board doesn't show, `OPS-1` for 1.
    pub(crate) fn add_elsewhere(&mut self, number: u64, sprint: Option<u64>) {
        self.add(number, sprint);
        self.issue(number).key = format!("OPS-{number}");
    }

    /// Adds a sub-task of a story, in the same sprint.
    pub(crate) fn add_sub_task(&mut self, number: u64, of: u64) {
        let parent = self.issue(of).clone();
        self.add(number, parent.sprint);
        let issue = self.issue(number);
        issue.key = parent.key.replace(&of.to_string(), &number.to_string());
        issue.fields["issuetype"] = json!({"name": "Sub-task", "subtask": true});
        issue.fields["parent"] = json!({"id": parent.id.to_string(), "key": parent.key});
    }

    /// Puts a story into the last column.
    pub(crate) fn finish(&mut self, number: u64) {
        let category = json!({"key": "done"});
        let status = json!({"id": "4", "name": "Done", "statusCategory": category});
        self.set(number, "status", status);
    }
}

fn is(sprint: &Value, id: &str) -> bool {
    id.parse().is_ok_and(|id: u64| sprint["id"] == id)
}

fn is_sub_task(issue: &Issue) -> bool {
    issue.fields["issuetype"]["subtask"] == true
}

/// Such as `(10001,10002)`.
fn numbers(text: &str) -> Option<Vec<u64>> {
    let list = text.strip_prefix('(')?.strip_suffix(')')?;
    list.split(',').map(|x| x.parse().ok()).collect()
}
