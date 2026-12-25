//! Changes of the small Jira, as strict as its documentation.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::data::{Data, Issue, param, shown};
use super::{Reply, Seen};
use crate::domain::ON_BOARD;

/// A way of the workflow, from one status or from all.
#[derive(Clone)]
pub(crate) struct Way {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) from: Option<&'static str>,
    pub(crate) to: (&'static str, &'static str),
    pub(crate) looped: bool,
    pub(crate) fields: Value,
}

pub(crate) fn way(
    id: &'static str,
    name: &'static str,
    from: Option<&'static str>,
    to: (&'static str, &'static str),
) -> Way {
    Way {
        id,
        name,
        from,
        to,
        looped: false,
        fields: json!({}),
    }
}

/// When the connection breaks during a change.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Loss {
    BeforeIt,
    AfterIt,
}

#[derive(Clone)]
pub(crate) struct Writes {
    pub(crate) ways: Vec<Way>,
    /// Whether the user may move stories.
    pub(crate) can_move: bool,
    /// Whether the lists go on showing what was there before the first change.
    pub(crate) lags: bool,
    /// What happens to the next change.
    pub(crate) loss: Option<Loss>,
    /// What someone else does right before the next change.
    pub(crate) just_before: Option<fn(&mut Data)>,
    /// What someone else does right after the next change.
    pub(crate) meanwhile: Option<fn(&mut Data)>,
    /// The stories that Jira leaves out of a change of several.
    pub(crate) locked: Vec<u64>,
    /// The stories whose rank fails.
    pub(crate) unranked: Vec<u64>,
}

impl Writes {
    /// To Do (1), In Progress (2), In Review (3), Done (4).
    pub(crate) fn new() -> Self {
        Self {
            ways: vec![
                way("11", "Stop", Some("2"), ("1", "To Do")),
                way("21", "Start", Some("1"), ("2", "In Progress")),
                way("31", "Review", Some("2"), ("3", "In Review")),
                way("41", "Finish", None, ("4", "Done")),
            ],
            can_move: true,
            lags: false,
            loss: None,
            just_before: None,
            meanwhile: None,
            locked: Vec::new(),
            unranked: Vec::new(),
        }
    }
}

pub(super) const RANK_FIELD: u64 = 10_019;

/// The story next to which others go, and whether they go after it.
type Beside = Option<(u64, bool)>;

impl Data {
    /// Answers what is about one story, and all changes.
    pub(super) fn write(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path();
        let (get, post) = (seen.method == "GET", seen.method == "POST");
        if let Some(part) = path.strip_prefix("/rest/api/3/issue/") {
            return match part.split_once('/') {
                Some((id, "transitions")) if get => Some(self.ways_of(id, seen)),
                Some((id, "transitions")) if post => {
                    let id = id.to_string();
                    Some(self.make(|data| data.go(&id, seen)))
                }
                None if seen.method == "DELETE" => {
                    let key = part.to_string();
                    Some(self.make(|data| data.delete(&key, seen)))
                }
                _ => None,
            };
        }
        let part = path.strip_prefix("/rest/agile/1.0/")?;
        let parts: Vec<&str> = part.split('/').collect();
        match parts.as_slice() {
            ["issue", "rank"] if seen.method == "PUT" => Some(self.make(|x| x.rank(seen))),
            ["issue", id] if get => Some(self.single(id, seen)),
            ["sprint", id, "issue"] if post => {
                let id = id.parse().ok()?;
                Some(self.make(|data| data.move_to_sprint(id, seen)))
            }
            ["board", board, "issue"] if post && *board == self.board.to_string() => {
                Some(self.make(|data| data.move_to_board(seen)))
            }
            ["backlog", board, "issue"] if post && *board == self.board.to_string() => {
                Some(self.make(|data| data.move_to_backlog(seen)))
            }
            _ => None,
        }
    }

    fn delete(&mut self, key: &str, seen: &Seen) -> Reply {
        if self.denied.contains(&"DELETE_ISSUES") {
            return Reply::error(
                403,
                "You do not have permission to delete issues in this project.",
            );
        }
        if !seen.body.is_empty() || seen.url.query().is_some() {
            return Reply::error(400, "This request has no body and deletes no subtasks.");
        }
        let Some(at) = self.issues.iter().position(|x| x.key == key) else {
            return Reply::error(
                404,
                "Issue does not exist or you do not have permission to see it.",
            );
        };
        self.issues.remove(at);
        Reply::text(204, "")
    }

    pub(super) fn make(&mut self, change: impl FnOnce(&mut Self) -> Reply) -> Reply {
        let loss = self.writes.loss.take();
        if loss == Some(Loss::BeforeIt) {
            return Reply::text(204, "").lost();
        }
        if self.writes.lags && self.lagging.is_none() {
            self.lagging = Some(self.issues.clone());
        }
        let nobody = |_: &mut Self| {};
        self.writes.just_before.take().unwrap_or(nobody)(self);
        let reply = change(self);
        self.writes.meanwhile.take().unwrap_or(nobody)(self);
        if loss.is_some() { reply.lost() } else { reply }
    }

    /// What the lists show after a change: the named stories as they are, but
    /// still in the old order.
    pub(super) fn in_old_order(&self, old: &[Issue], named: &HashSet<u64>) -> Vec<Issue> {
        let now = |x: &Issue| {
            self.issues
                .iter()
                .find(|y| y.id == x.id && named.contains(&x.id))
        };
        old.iter().map(|x| now(x).unwrap_or(x).clone()).collect()
    }

    fn find(&self, id: &str) -> Option<&Issue> {
        let is_it = |x: &&Issue| x.id.to_string() == id || x.key == id;
        self.issues.iter().find(is_it)
    }

    /// Only the address for boards knows a field with the name `sprint`.
    fn single(&self, id: &str, seen: &Seen) -> Reply {
        let Some(issue) = self.find(id) else {
            return Reply::error(404, "Issue does not exist.");
        };
        let fields = param(seen, "fields").unwrap_or_default();
        let mut answer = shown(issue, &fields);
        if fields.split(',').any(|x| x == "sprint") {
            let sprint = self.sprints.iter().find(|x| x["id"] == json!(issue.sprint));
            answer["fields"]["sprint"] = sprint.cloned().unwrap_or_default();
        }
        Reply::json(200, &answer)
    }

    fn ways_from(&self, issue: &Issue) -> Vec<Way> {
        let status = issue.fields["status"]["id"].as_str();
        let ways = self.writes.ways.iter().filter(|_| self.writes.can_move);
        let fits = |x: &&Way| x.from.is_none() || x.from == status;
        ways.filter(fits).cloned().collect()
    }

    fn ways_of(&self, id: &str, seen: &Seen) -> Reply {
        let Some(issue) = self.find(id) else {
            return Reply::error(404, "Issue does not exist.");
        };
        let has_fields = param(seen, "expand").as_deref() == Some("transitions.fields");
        let shown = |way: &Way| {
            let (id, name) = way.to;
            let mut shown = json!({
                "id": way.id, "name": way.name, "to": {"id": id, "name": name},
                "looped": way.looped, "isAvailable": true,
            });
            if has_fields {
                shown["fields"] = way.fields.clone();
            }
            shown
        };
        let ways: Vec<Value> = self.ways_from(issue).iter().map(shown).collect();
        Reply::json(200, &json!({ "transitions": ways }))
    }

    fn go(&mut self, id: &str, seen: &Seen) -> Reply {
        let body = match body(seen, &["transition", "fields"]) {
            Ok(body) => body,
            Err(reply) => return reply,
        };
        let Some(issue) = self.find(id).cloned() else {
            return Reply::error(404, "Issue does not exist.");
        };
        let ways = self.ways_from(&issue);
        let Some(way) = ways.iter().find(|x| body["transition"]["id"] == x.id) else {
            return Reply::error(400, "This transition is not valid for this issue.");
        };
        if let Some(wrong) = wrong_field(way, &body["fields"], &issue) {
            let errors = json!({ "errorMessages": [], "errors": wrong });
            return Reply::json(400, &errors);
        }
        let number = issue.id - 10_000;
        for (name, value) in body["fields"].as_object().into_iter().flatten() {
            self.set(number, name, value.clone());
        }
        let (id, name) = way.to;
        self.set(number, "status", json!({"id": id, "name": name}));
        Reply::text(204, "")
    }

    fn rank(&mut self, seen: &Seen) -> Reply {
        match self.asked_place(seen) {
            Ok((ids, place)) if place.is_some() => self.placed(&ids, place),
            Ok(_) => Reply::error(400, "Say where to rank the issues."),
            Err(reply) => reply,
        }
    }

    fn move_to_sprint(&mut self, id: u64, seen: &Seen) -> Reply {
        let (ids, place) = match self.asked_place(seen) {
            Ok(asked) => asked,
            Err(reply) => return reply,
        };
        let Some(sprint) = self.sprints.iter().find(|x| x["id"] == id) else {
            return Reply::error(404, "Sprint does not exist.");
        };
        if sprint["state"] == "closed" {
            return Reply::error(400, "Issues can only be moved to open or active sprints.");
        }
        let is_new = |x: &&Issue| ids.contains(&x.id) && self.is_too_new(x);
        if let Some(issue) = self.issues.iter().find(is_new) {
            return super::create::unknown_to_the_board(issue);
        }
        let locked = self.leave(&ids, Some(id));
        self.placed(&ids, place);
        if locked {
            return Reply::error(400, "Some issues are locked.");
        }
        Reply::text(204, "")
    }

    fn move_to_backlog(&mut self, seen: &Seen) -> Reply {
        self.move_beside_backlog(None, seen)
    }

    /// Only from the backlog of a board without sprints.
    fn move_to_board(&mut self, seen: &Seen) -> Reply {
        if !self.sprints.is_empty() {
            return Reply::error(400, "Use a sprint of this board.");
        }
        self.move_beside_backlog(Some(ON_BOARD), seen)
    }

    fn move_beside_backlog(&mut self, list: Option<u64>, seen: &Seen) -> Reply {
        if !self.has_backlog_list() {
            return Reply::error(400, "Backlogs are not supported on this board");
        }
        match self.asked_place(seen) {
            Ok((ids, place)) => {
                self.leave(&ids, list);
                self.placed(&ids, place)
            }
            Err(reply) => reply,
        }
    }

    /// Changes the sprint of all that are not locked, and says if some are.
    pub(super) fn leave(&mut self, ids: &[u64], sprint: Option<u64>) -> bool {
        let (now, locked) = (self.clock.now(), self.writes.locked.clone());
        for issue in &mut self.issues {
            if ids.contains(&issue.id) && !locked.contains(&(issue.id - 10_000)) {
                (issue.sprint, issue.updated) = (sprint, now);
            }
        }
        ids.iter().any(|id| locked.contains(&(id - 10_000)))
    }

    /// Ranks the stories in the given order. The rank doesn't count as an update.
    fn placed(&mut self, ids: &[u64], place: Beside) -> Reply {
        let fails = |id: &u64| {
            let number = id - 10_000;
            self.writes.unranked.contains(&number) || self.writes.locked.contains(&number)
        };
        let (failed, ranked): (Vec<u64>, Vec<u64>) = ids.iter().copied().partition(fails);
        if let Some((other, is_after)) = place {
            let is_moving = |x: &Issue| ranked.contains(&x.id);
            let (moving, mut rest): (Vec<_>, Vec<_>) = self.issues.drain(..).partition(is_moving);
            let at = rest.iter().position(|x| x.id == other).expect("a neighbor");
            for (at, id) in (at + usize::from(is_after)..).zip(&ranked) {
                let issue = moving.iter().find(|x| x.id == *id).expect("a story");
                rest.insert(at, issue.clone());
            }
            self.issues = rest;
        }
        if failed.is_empty() {
            return Reply::text(204, "");
        }
        let entry = |id: &u64| {
            if failed.contains(id) {
                json!({"issueId": id, "status": 503, "errors": ["Jira can't rank this now."]})
            } else {
                json!({"issueId": id, "status": 200})
            }
        };
        let entries: Vec<Value> = ids.iter().map(entry).collect();
        Reply::json(207, &json!({ "entries": entries }))
    }

    /// The stories of a request, and the one that they go before or after.
    fn asked_place(&self, seen: &Seen) -> Result<(Vec<u64>, Beside), Reply> {
        let names = [
            "issues",
            "rankBeforeIssue",
            "rankAfterIssue",
            "rankCustomFieldId",
        ];
        let body = body(seen, &names)?;
        let wrong = |text: &str| Reply::error(400, text);
        let is_plain = |x: &Issue| x.fields["issuetype"]["subtask"] == false;
        let find = |name: &Value| self.find(name.as_str()?).filter(|x| is_plain(x));
        let issues = body["issues"].as_array().into_iter().flatten().map(find);
        let issues: Option<Vec<u64>> = issues.map(|x| Some(x?.id)).collect();
        let ids = issues.ok_or_else(|| wrong("Some issues can't be moved."))?;
        if ids.is_empty() || ids.len() > 50 {
            return Err(wrong("Between 1 and 50 issues can be moved at once."));
        }
        let field = &body["rankCustomFieldId"];
        if !field.is_null() && *field != RANK_FIELD {
            return Err(wrong("This is no rank field."));
        }
        let (name, is_after) = match (&body["rankBeforeIssue"], &body["rankAfterIssue"]) {
            (Value::Null, Value::Null) => return Ok((ids, None)),
            (before, Value::Null) => (before, false),
            (Value::Null, after) => (after, true),
            _ => return Err(wrong("Name only one place.")),
        };
        let other = find(name).filter(|x| !ids.contains(&x.id));
        let other = other.ok_or_else(|| wrong("Nothing can be ranked next to this issue."))?;
        Ok((ids, Some((other.id, is_after))))
    }
}

/// The body of a change, which may have only these parts.
pub(super) fn body(seen: &Seen, names: &[&str]) -> Result<Value, Reply> {
    assert_eq!(seen.headers["content-type"], "application/json");
    let body: Value = serde_json::from_slice(&seen.body).expect("JSON");
    let mut parts = body.as_object().expect("an object").keys();
    if let Some(odd) = parts.find(|name| !names.contains(&name.as_str())) {
        return Err(Reply::error(400, &format!("Unrecognized field \"{odd}\".")));
    }
    Ok(body)
}

/// What is wrong with the fields of a transition.
fn wrong_field(way: &Way, given: &Value, issue: &Issue) -> Option<Value> {
    let screen = way.fields.as_object().expect("fields");
    for (name, value) in given.as_object().into_iter().flatten() {
        let Some(field) = screen.get(name) else {
            return Some(json!({ name: "Field cannot be set. It is not on the screen." }));
        };
        let has_option = |x: &Value| x["id"] == value["id"];
        let is_right = match field["schema"]["type"].as_str().expect("a type") {
            "number" => value.is_number(),
            "string" if field["schema"]["custom"].is_string() => value["type"] == "doc",
            "string" => value.is_string(),
            _ => field["allowedValues"]
                .as_array()
                .expect("values")
                .iter()
                .any(has_option),
        };
        if !is_right {
            return Some(json!({ name: "Operation value has the wrong form." }));
        }
    }
    let lacks = |(name, field): &(&String, &Value)| {
        let has = !given[name.as_str()].is_null() || !issue.fields[name.as_str()].is_null();
        field["required"] == true && !has
    };
    let (name, field) = screen.iter().find(lacks)?;
    let text = format!("{} is required.", field["name"].as_str().expect("a name"));
    Some(json!({ name: text }))
}
