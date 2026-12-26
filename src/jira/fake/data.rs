//! A small Jira that holds boards, sprints and stories.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::create::Forms;
use super::posts::Posts;
use super::writes::{RANK_FIELD, Writes, way};
use super::{Reply, Seen};
use crate::domain::ON_BOARD;

/// The time in this Jira and on the computer of the user.
#[derive(Clone)]
pub(crate) struct TestClock {
    start: Instant,
    slept: Arc<Mutex<Duration>>,
}

impl TestClock {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
            slept: Arc::default(),
        }
    }

    pub(crate) fn now(&self) -> Timestamp {
        let start: Timestamp = "2026-12-22T09:00:00Z".parse().expect("a time");
        start + self.running()
    }

    /// The time since some moment, as the computer counts it.
    pub(crate) fn running(&self) -> Duration {
        self.start.elapsed() + *self.slept.lock().expect("lock")
    }

    /// Lets time pass that the clock of Tokio doesn't notice.
    pub(crate) fn sleep(&self, time: Duration) {
        *self.slept.lock().expect("lock") += time;
    }
}

#[derive(Clone)]
pub(crate) struct Issue {
    pub(crate) id: u64,
    pub(crate) key: String,
    pub(crate) sprint: Option<u64>,
    pub(crate) fields: Value,
    pub(crate) updated: Timestamp,
    pub(crate) created: Timestamp,
    pub(crate) properties: serde_json::Map<String, Value>,
    /// The entries of its changelog.
    pub(crate) history: Vec<Value>,
    /// How many older ones an answer leaves out.
    pub(crate) older_history: usize,
}

/// One board with its stories.
#[derive(Clone)]
pub(crate) struct Data {
    pub(crate) board: u64,
    /// `scrum`, `kanban` or `simple`.
    pub(crate) kind: &'static str,
    /// What is turned on. Only a `simple` board, of a team-managed project, tells.
    pub(crate) features: Vec<&'static str>,
    /// The projects that the filter of the board lets through.
    pub(crate) projects: Vec<&'static str>,
    pub(crate) columns: Value,
    /// How Jira counts for the limits of the columns.
    pub(crate) constraint: &'static str,
    pub(crate) estimation: Value,
    pub(crate) sprints: Vec<Value>,
    /// In rank order.
    pub(crate) issues: Vec<Issue>,
    /// The lists still show this, except for stories that are named.
    pub(crate) lagging: Option<Vec<Issue>>,
    /// By the ID of the story, oldest first.
    pub(crate) comments: HashMap<u64, Vec<Value>>,
    pub(crate) can_see: bool,
    /// Names of permissions that the user lacks.
    pub(crate) denied: Vec<&'static str>,
    /// The same for single projects.
    pub(crate) denied_in: Vec<(&'static str, &'static str)>,
    /// The most stories on a page, whatever was asked for.
    pub(crate) page: usize,
    /// Answers for paths that don't work.
    pub(crate) broken: HashMap<String, Reply>,
    /// How long the usual answers for these paths take.
    pub(crate) slow: HashMap<String, Duration>,
    /// Answers that are given once each, before all others.
    pub(crate) once: HashMap<String, VecDeque<Reply>>,
    /// Whether the lists of IDs come with keys.
    pub(crate) ids_have_keys: bool,
    pub(crate) clock: TestClock,
    pub(crate) writes: Writes,
    pub(crate) forms: Forms,
    pub(crate) posts: Posts,
}

impl Data {
    /// A scrum board with an active sprint 1, a future sprint 2, and the
    /// stories 10001 (PAY-1) to 10004: two in sprint 1, one in sprint 2, one
    /// in the backlog.
    pub(crate) fn scrum() -> Self {
        let mut data = Self {
            board: 7,
            kind: "scrum",
            features: Vec::new(),
            projects: vec!["PAY", "WEB"],
            columns: json!([
                {"name": "To Do", "statuses": [{"id": "1"}]},
                {"name": "In Progress", "statuses": [{"id": "2"}, {"id": "3"}]},
                {"name": "Done", "statuses": [{"id": "4"}]},
            ]),
            constraint: "none",
            estimation: json!({"type": "field", "field": {"fieldId": "customfield_10016"}}),
            sprints: vec![
                json!({"id": 1, "name": "Sprint 1", "state": "active", "goal": "Cards",
                       "endDate": "2026-12-31T23:30:00.000-05:00"}),
                json!({"id": 2, "name": "Sprint 2", "state": "future"}),
            ],
            issues: Vec::new(),
            lagging: None,
            comments: HashMap::new(),
            can_see: true,
            denied: Vec::new(),
            denied_in: Vec::new(),
            page: 100,
            broken: HashMap::new(),
            slow: HashMap::new(),
            once: HashMap::new(),
            ids_have_keys: false,
            clock: TestClock::new(),
            writes: Writes::new(),
            forms: Forms::new(),
            posts: Posts::new(),
        };
        for (number, sprint) in [(1, Some(1)), (2, Some(1)), (3, Some(2)), (4, None)] {
            data.add(number, sprint);
        }
        // They are older than anything a test does.
        data.clock.sleep(Duration::from_secs(24 * 60 * 60));
        data
    }

    /// The same stories on a board without sprints, of a company-managed project.
    /// Its backlog is off, but its column is always named, without a status.
    pub(crate) fn kanban() -> Self {
        let mut data = Self {
            kind: "kanban",
            estimation: Value::Null,
            sprints: Vec::new(),
            ..Self::scrum()
        };
        let columns = data.columns.as_array_mut().expect("columns");
        columns.insert(0, json!({"name": "Backlog", "statuses": []}));
        for issue in &mut data.issues {
            issue.sprint = None;
        }
        data
    }

    /// The same with a backlog, which has PAY-3 and PAY-4. A status leads there.
    pub(crate) fn kanban_with_backlog() -> Self {
        let mut data = Self::kanban();
        data.columns[0]["statuses"] = json!([{"id": "9"}]);
        for number in [3, 4] {
            data.issue(number).fields["status"] = json!({"id": "9", "name": "Backlog"});
        }
        data.writes.ways.extend([
            way("51", "Select", Some("9"), ("1", "To Do")),
            way("61", "Put back", None, ("9", "Backlog")),
        ]);
        data
    }

    /// The board of a team-managed project without sprints. Its backlog, which
    /// has PAY-3 and PAY-4, is a list of its own.
    pub(crate) fn team_kanban() -> Self {
        let mut data = Self {
            kind: "simple",
            features: vec!["BACKLOG"],
            ..Self::kanban()
        };
        data.columns.as_array_mut().expect("columns").remove(0);
        for number in [1, 2] {
            data.issue(number).sprint = Some(ON_BOARD);
        }
        data
    }

    fn has_sprints(&self) -> bool {
        self.kind == "scrum" || self.features.contains(&"SPRINTS")
    }

    /// Whether the backlog is a list, and not a column.
    pub(super) fn has_backlog_list(&self) -> bool {
        self.kind == "scrum" || self.features.contains(&"BACKLOG")
    }

    /// The statuses of the column that is the backlog.
    fn backlog_statuses(&self) -> Vec<Value> {
        let first = &self.columns[0]["statuses"];
        let statuses = first.as_array().into_iter().flatten();
        let statuses = statuses.filter(|_| self.kind == "kanban");
        statuses.map(|x| x["id"].clone()).collect()
    }

    /// Adds PAY-`number` at the end.
    pub(crate) fn add(&mut self, number: u64, sprint: Option<u64>) {
        self.issues.push(Issue {
            id: 10_000 + number,
            key: format!("PAY-{number}"),
            sprint,
            fields: json!({
                "summary": format!("Story {number}"),
                "issuetype": {"name": "Story", "subtask": false},
                "status": {"id": "1", "name": "To Do"},
                "project": {"key": "PAY", "projectTypeKey": "software"},
            }),
            updated: self.clock.now(),
            created: self.clock.now(),
            properties: serde_json::Map::new(),
            history: Vec::new(),
            older_history: 0,
        });
    }

    pub(crate) fn issue(&mut self, number: u64) -> &mut Issue {
        let mut issues = self.issues.iter_mut();
        let issue = issues.find(|issue| issue.id == 10_000 + number);
        issue.expect("a story")
    }

    /// Changes a field, which also changes the time of the last update.
    pub(crate) fn set(&mut self, number: u64, field: &str, value: Value) {
        let now = self.clock.now();
        let issue = self.issue(number);
        issue.fields[field] = value;
        issue.updated = now;
    }

    pub(crate) fn remove(&mut self, number: u64) -> Issue {
        let at = self.issues.iter().position(|x| x.id == 10_000 + number);
        self.issues.remove(at.expect("a story"))
    }

    /// The next request for this path gets this answer.
    pub(crate) fn once(&mut self, path: &str, reply: Reply) {
        self.once.entry(path.into()).or_default().push_back(reply);
    }

    pub(super) fn answer(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path();
        let once = self.once.get_mut(path).and_then(VecDeque::pop_front);
        if once.is_some() {
            return once;
        }
        if let Some(reply) = self.broken.get(path) {
            return Some(reply.clone());
        }
        let slow = self.slow.get(path).copied();
        let reply = self.usual_answer(seen)?;
        Some(match slow {
            Some(delay) => reply.after(delay),
            None => reply,
        })
    }

    fn usual_answer(&mut self, seen: &Seen) -> Option<Reply> {
        let path = seen.url.path();
        if (&*seen.method, path) == ("POST", "/rest/api/3/issue/bulkfetch") {
            return Some(self.bulk(seen));
        }
        if let Some(reply) = self.answer_post(seen) {
            return Some(reply);
        }
        if let Some(reply) = self.answer_new(seen) {
            return Some(reply);
        }
        if let Some(reply) = self.answer_edit(seen) {
            return Some(reply);
        }
        if let Some(reply) = self.answer_sprint(seen) {
            return Some(reply);
        }
        if let Some(reply) = self.write(seen) {
            return Some(reply);
        }
        if seen.method != "GET" {
            return None;
        }
        if path == "/rest/api/3/mypermissions" {
            let asked = param(seen, "permissions").unwrap_or_default();
            let project = param(seen, "projectKey").unwrap_or_default();
            let permission = |name: &str| {
                let has_it = match name {
                    "BROWSE_PROJECTS" => self.can_see,
                    name => {
                        let is_denied = self.denied_in.contains(&(&*project, name));
                        !is_denied && !self.denied.contains(&name)
                    }
                };
                (name.to_string(), json!({ "havePermission": has_it }))
            };
            let all: serde_json::Map<_, _> = asked.split(',').map(permission).collect();
            return Some(Reply::json(200, &json!({ "permissions": all })));
        }
        if path == "/rest/agile/1.0/board" {
            let board = json!({"id": self.board, "name": "Payments", "type": self.kind});
            return Some(self.counted(&[board], seen));
        }
        if let Some(reply) = self.whole(seen) {
            return Some(reply);
        }
        let board = self.board;
        if let Some(part) = path.strip_prefix(&format!("/rest/agile/1.0/board/{board}/")) {
            return self.about_the_board(part, seen);
        }
        let part = path.strip_prefix(&format!("/rest/software/1.0/board/{board}/"))?;
        let sprint = part.strip_prefix("sprint/");
        let sprint = sprint.and_then(|part| part.strip_suffix("/issue")?.parse().ok());
        let status = |x: &Issue| x.fields["status"]["id"].clone();
        let (all, done) = (self.statuses(|_| true), self.done());
        let column = self.backlog_statuses();
        match (part, sprint) {
            ("issue", _) => Some(self.stories(seen, |x| all.contains(&status(x)))),
            ("backlog", _) if !column.is_empty() => {
                Some(self.stories(seen, |x| column.contains(&status(x))))
            }
            ("backlog", _) if !self.has_backlog_list() => {
                let text = "Backlogs are not supported on this board";
                Some(Reply::error(400, text))
            }
            ("backlog", _) => Some(self.stories(seen, |x| {
                !self.is_open(x.sprint) && !done.contains(&status(x))
            })),
            (_, Some(id)) if self.sprints.iter().any(|x| x["id"] == id) => {
                Some(self.stories(seen, |x| x.sprint == Some(id)))
            }
            _ => None,
        }
    }

    /// Whether this is an active or a future sprint, or the board itself.
    fn is_open(&self, sprint: Option<u64>) -> bool {
        if sprint == Some(ON_BOARD) {
            return true;
        }
        let mut sprints = self.sprints.iter();
        sprint.is_some_and(|id| sprints.any(|x| x["id"] == id && x["state"] != "closed"))
    }

    fn statuses(&self, is_in: impl Fn(&Value) -> bool) -> Vec<Value> {
        let columns = self.columns.as_array().into_iter().flatten();
        let statuses = columns
            .filter(|x| is_in(x))
            .filter_map(|x| x["statuses"].as_array());
        statuses.flatten().map(|x| x["id"].clone()).collect()
    }

    /// The statuses of the last column that has some.
    fn done(&self) -> Vec<Value> {
        let mut columns = self.columns.as_array().into_iter().flatten();
        let last = columns.rfind(|x| x["statuses"] != json!([]));
        self.statuses(|x| Some(x) == last)
    }

    /// Stories by ID. They never lag behind.
    fn bulk(&self, seen: &Seen) -> Reply {
        let asked: Value = serde_json::from_slice(&seen.body).expect("JSON");
        let ids = asked["issueIdsOrKeys"].as_array().expect("IDs");
        if ids.len() > 100 {
            return Reply::error(400, "Too many issues.");
        }
        let fields: Vec<&str> = asked["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let issues = self
            .issues
            .iter()
            .filter(|x| ids.contains(&json!(x.id.to_string())));
        let issues: Vec<Value> = issues.map(|x| shown(x, &fields.join(","))).collect();
        Reply::json(200, &json!({"issues": issues, "issueErrors": []}))
    }

    fn about_the_board(&self, part: &str, seen: &Seen) -> Option<Reply> {
        match part {
            "configuration" => Some(Reply::json(
                200,
                &json!({
                    "id": self.board,
                    "type": self.kind,
                    "location": {"type": "project", "key": "PAY"},
                    "columnConfig": {
                        "columns": self.columns, "constraintType": self.constraint,
                    },
                    "estimation": self.estimation,
                    "ranking": {"rankCustomFieldId": RANK_FIELD},
                }),
            )),
            "features" if self.kind != "simple" => {
                Some(Reply::error(400, "This board has no features."))
            }
            "features" => {
                let all = ["SPRINTS", "BACKLOG", "ESTIMATION"];
                let features = all.map(|name| {
                    let is_on = self.features.contains(&name);
                    let state = if is_on { "ENABLED" } else { "DISABLED" };
                    let name = format!("jsw.agility.{}", name.to_lowercase());
                    json!({"boardId": self.board, "feature": name, "state": state})
                });
                Some(Reply::json(200, &json!({ "features": features })))
            }
            "sprint" if self.has_sprints() => {
                let states = param(seen, "state").unwrap_or_default();
                let is_asked = |x: &&Value| states.split(',').any(|state| x["state"] == state);
                let sprints: Vec<Value> = self.sprints.iter().filter(is_asked).cloned().collect();
                Some(self.counted(&sprints, seen))
            }
            "sprint" => Some(Reply::error(400, "The board does not support sprints")),
            _ => None,
        }
    }

    /// A page of a list that is read by position.
    fn counted(&self, all: &[Value], seen: &Seen) -> Reply {
        let start = param(seen, "startAt").map_or(0, |x| x.parse().expect("a number"));
        let values: Vec<_> = all.iter().skip(start).take(self.page).collect();
        let is_last = start + values.len() >= all.len();
        Reply::json(200, &json!({"values": values, "isLast": is_last}))
    }

    /// A page of stories. The token is the position of the next one.
    fn stories(&self, seen: &Seen, is_in: impl Fn(&Issue) -> bool) -> Reply {
        let jql = param(seen, "jql");
        let only = jql.as_deref().and_then(only);
        let oldest = match jql.as_deref() {
            None => Timestamp::MIN,
            Some(_) if only.is_some() => Timestamp::MIN,
            Some(jql) => match minutes(jql) {
                Some(minutes) => self.clock.now() - Duration::from_secs(60 * minutes),
                None => return Reply::error(400, "The fake doesn't know this JQL."),
            },
        };
        let exists = |id: &u64| self.issues.iter().any(|x| x.id == *id);
        if let Some(gone) = only.iter().flatten().find(|id| !exists(id)) {
            let text = format!("An issue with key '{gone}' does not exist for field 'id'.");
            return Reply::error(400, &text);
        }
        let is_asked = |x: &Issue| only.as_ref().is_none_or(|only| only.contains(&x.id));
        let named = seen
            .url
            .query_pairs()
            .filter(|(name, _)| name == "reconcileIssues");
        if named.count() > 50 {
            return Reply::error(400, "Too many issues to reconcile.");
        }
        let all = self.visible(seen);
        let all: Vec<&Issue> = all
            .iter()
            .filter(|x| self.shows(x) && is_in(x) && is_asked(x) && x.updated >= oldest)
            .collect();
        let start = param(seen, "nextPageToken").map_or(0, |x| x.parse().expect("a token"));
        let asked: usize = param(seen, "maxResults").map_or(50, |x| x.parse().expect("a number"));
        if asked > 5000 {
            return Reply::error(400, "maxResults is too large.");
        }
        let end = all.len().min(start + asked.min(self.page));
        let fields = param(seen, "fields").unwrap_or_default();
        let shown = |x: &&Issue| {
            let mut issue = shown(x, &fields);
            if fields == "id" && !self.ids_have_keys {
                issue["key"].take();
            }
            issue
        };
        let issues: Vec<Value> = all[start..end].iter().map(shown).collect();
        let mut page = json!({ "issues": issues });
        if end < all.len() {
            page["nextPageToken"] = json!(end.to_string());
        }
        Reply::json(200, &page)
    }

    fn shows(&self, issue: &Issue) -> bool {
        let project = issue.key.split('-').next().unwrap_or_default();
        self.projects.contains(&project)
    }

    fn visible(&self, seen: &Seen) -> Vec<Issue> {
        let Some(lagging) = &self.lagging else {
            let known = self.issues.iter().filter(|issue| !self.is_too_new(issue));
            return known.cloned().collect();
        };
        let named = seen.url.query_pairs();
        let named: HashSet<u64> = named
            .filter(|(name, _)| name == "reconcileIssues")
            .map(|(_, id)| id.parse().expect("an ID"))
            .collect();
        if self.writes.lags {
            return self.in_old_order(lagging, &named);
        }
        let old = lagging.iter().filter(|x| !named.contains(&x.id));
        let mut all: Vec<Issue> = old.cloned().collect();
        for (at, issue) in self.issues.iter().enumerate() {
            if named.contains(&issue.id) {
                all.insert(at.min(all.len()), issue.clone());
            }
        }
        all
    }
}

/// A story with only the fields that were asked for.
pub(super) fn shown(issue: &Issue, asked: &str) -> Value {
    let fields = issue.fields.as_object().into_iter().flatten();
    let mut fields: serde_json::Map<_, _> = fields
        .filter(|(name, _)| asked.split(',').any(|x| x == *name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if asked.split(',').any(|x| x == "updated") {
        let time = issue.updated.strftime("%Y-%m-%dT%H:%M:%S.%3f+0000");
        fields.insert("updated".into(), json!(time.to_string()));
    }
    json!({"id": issue.id.to_string(), "key": issue.key, "fields": fields})
}

/// The minutes of `updated >= "-5m"`.
fn minutes(jql: &str) -> Option<u64> {
    let minutes = jql.strip_prefix("updated >= \"-")?;
    minutes.strip_suffix("m\"")?.parse().ok()
}

/// The IDs of `id in (10001, 10002)`.
fn only(jql: &str) -> Option<Vec<u64>> {
    let ids = jql.strip_prefix("id in (")?.strip_suffix(')')?;
    ids.split(',').map(|id| id.trim().parse().ok()).collect()
}

pub(super) fn param(seen: &Seen, name: &str) -> Option<String> {
    let mut pairs = seen.url.query_pairs();
    let (_, value) = pairs.find(|(other, _)| other == name)?;
    Some(value.into_owned())
}
