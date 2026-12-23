//! Whole stories with their comments, as strict as Jira's documentation.

use serde_json::{Value, json};

use super::data::{Data, Issue, param, shown};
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
            Reply::json(200, &shown(issue, &fields))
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
        let comments: Vec<_> = all.iter().skip(start).take(most).collect();
        let page = json!({
            "comments": comments, "startAt": start, "maxResults": most, "total": all.len(),
        });
        Reply::json(200, &page)
    }
}
