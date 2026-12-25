//! Whole stories with their comments, as strict as Jira's documentation.

use serde_json::{Value, json};

use super::data::{Data, Issue, param, shown};
use super::posts::without_mark;
use super::{Reply, Seen};

const ISSUE: &str = "/rest/api/3/issue/";

impl Data {
    /// Gives PAY-`number` these comments, oldest first.
    pub(crate) fn comment(&mut self, number: u64, comments: Vec<Value>) {
        self.comments.insert(10_000 + number, comments);
    }

    /// `None` if the request is about something else.
    pub(super) fn whole(&self, seen: &Seen) -> Option<Reply> {
        let part = seen.url.path().strip_prefix(ISSUE)?;
        let (name, is_thread) = match part.strip_suffix("/comment") {
            Some(name) => (name, true),
            None => (part, false),
        };
        if name.contains('/') {
            return None;
        }
        let known: &[&str] = if is_thread {
            &["startAt", "maxResults", "orderBy", "expand"]
        } else {
            &["fields", "fieldsByKeys", "expand", "properties", "failFast"]
        };
        let mut names = seen.url.query_pairs();
        if let Some((odd, _)) = names.find(|(name, _)| !known.contains(&&**name)) {
            let text = format!("The documentation has no parameter {odd}.");
            return Some(Reply::error(400, &text));
        }
        // Jira takes the ID or the key, in any case.
        let is_it = |x: &&Issue| x.id.to_string() == name || x.key.eq_ignore_ascii_case(name);
        let Some(issue) = self.issues.iter().find(is_it) else {
            let text = "Issue does not exist or you do not have permission to see it.";
            return Some(Reply::error(404, text));
        };
        Some(if is_thread {
            self.thread(issue, seen)
        } else {
            let fields = param(seen, "fields").expect("all fields would be too many");
            let mut answer = shown(issue, &fields);
            if fields.split(',').any(|name| name == "created") {
                answer["fields"]["created"] = json!(issue.created.to_string());
            }
            for (name, nothing) in untouched() {
                let is_asked = fields.split(',').any(|field| field == name);
                if is_asked && issue.fields.get(name).is_none() {
                    answer["fields"][name] = nothing;
                }
            }
            let is_set = issue.fields.get("comment").is_some();
            if !is_set && fields.split(',').any(|name| name == "comment") {
                let comments = self.comments.get(&issue.id).map_or(0, Vec::len);
                answer["fields"]["comment"] = json!({"comments": [], "total": comments});
            }
            if param(seen, "properties").is_some() {
                answer["properties"] = json!(issue.properties);
            }
            if param(seen, "expand").as_deref() == Some("changelog") {
                let late = self.forms.old_history.get();
                self.forms.old_history.set(late.saturating_sub(1));
                let entries = &issue.history[late.min(1).min(issue.history.len())..];
                answer["changelog"] =
                    json!({"histories": entries, "total": entries.len() + issue.older_history});
            }
            Reply::json(200, &answer)
        })
    }

    fn thread(&self, issue: &Issue, seen: &Seen) -> Reply {
        let mut all = self.comments.get(&issue.id).cloned().unwrap_or_default();
        match param(seen, "orderBy").as_deref() {
            None | Some("created" | "+created") => {}
            Some("-created") => all.reverse(),
            Some(_) => return Reply::error(400, "Comments can only be ordered by created."),
        }
        let number = |name, normal| {
            param(seen, name).map_or(Some(normal), |text| text.parse::<usize>().ok())
        };
        let (Some(start), Some(most)) = (number("startAt", 0), number("maxResults", 100)) else {
            return Reply::error(400, "This is no number.");
        };
        let most = most.min(self.page);
        let is_told = param(seen, "expand").as_deref() == Some("properties");
        let is_told = is_told && !self.posts.hides_properties;
        let comments = all.iter().skip(start).take(most);
        let comments: Vec<_> = comments.map(|x| without_mark(x, is_told)).collect();
        let page = json!({
            "comments": comments, "startAt": start, "maxResults": most, "total": all.len(),
        });
        Reply::json(200, &page)
    }
}

/// What Jira says about parts that nobody has added.
fn untouched() -> [(&'static str, Value); 4] {
    [
        ("subtasks", json!([])),
        ("issuelinks", json!([])),
        ("attachment", json!([])),
        (
            "worklog",
            json!({"startAt": 0, "maxResults": 20, "total": 0, "worklogs": []}),
        ),
    ]
}
