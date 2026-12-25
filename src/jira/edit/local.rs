//! Edits stories that are only in memory, by the same rules as in Jira.

use serde_json::{Map, Value};

use super::now::{Now, values};
use super::open::opened;
use super::plan::{Planned, landed, plan};
use crate::domain::{Changed, Choice, Landed, OpenStory, SavedChange, StoryChange, StoryKey};
use crate::ports::PortError;

/// The field with the points.
const POINTS: &str = "points";

/// `issue` looks as Jira sends it, and `screen` has the fields to edit.
pub(crate) fn open(
    issue: &Value,
    screen: &Value,
    people: &[Choice],
    key: &StoryKey,
    site: &str,
) -> Result<OpenStory, PortError> {
    let now = Now::new(issue, Some(POINTS))?;
    Ok(opened(now, screen, people, key, site))
}

/// The issue after the change, if it was made.
pub(crate) fn edit(
    issue: &Value,
    change: &StoryChange,
) -> Result<(Option<Value>, Changed), PortError> {
    let now = Now::new(issue, Some(POINTS))?;
    let plan = match plan(change, &now)? {
        Planned::Go(plan) => plan,
        Planned::Not(answer) => return Ok((None, answer)),
    };
    let body = plan.body(&now, Some(POINTS)).unwrap_or_default();
    let fields = with_change(&now.raw, &body);
    let pick = |from: &Value| {
        let mut picked = values(from, Some(POINTS));
        picked.retain(|id, _| change.after.contains_key(id));
        picked
    };
    let saved = SavedChange {
        before: pick(&now.raw),
        now: pick(&fields),
        is_merged: plan.is_merged,
        ..SavedChange::default()
    };
    let mut issue = issue.clone();
    issue["fields"] = fields;
    Ok((Some(issue), Changed::Saved(Box::new(saved))))
}

pub(crate) fn find(issue: &Value, change: &StoryChange) -> Result<Landed, PortError> {
    landed(change, &Now::new(issue, Some(POINTS))?)
}

fn with_change(fields: &Value, body: &Value) -> Value {
    let parts = |value: &Value| value.as_object().cloned().unwrap_or_else(Map::new);
    let mut all = parts(fields);
    all.extend(parts(&body["fields"]));
    for (id, steps) in parts(&body["update"]) {
        let mut value = all.get(&id).cloned().unwrap_or_default();
        for step in steps.as_array().into_iter().flatten() {
            value = after_step(&value, step);
        }
        all.insert(id, value);
    }
    Value::Object(all)
}

/// The only `set` takes the epic away.
fn after_step(value: &Value, step: &Value) -> Value {
    if step.get("set").is_some() {
        return Value::Null;
    }
    let list = value.as_array().into_iter().flatten();
    let kept = list.filter(|one| step.get("remove") != Some(one));
    kept.chain(step.get("add")).cloned().collect()
}
