//! What of a change still has to be sent, now that others may have written too.

use serde_json::{Map, Value, json};

use super::super::adf::{self, Placeholder};
use super::blocks::{is_same, merge, text};
use super::now::Now;
use crate::domain::{Changed, Conflict, ESTIMATE, Landed, StoryChange, StoryValues, TEXT};
use crate::ports::PortError;

const LABELS: &str = "labels";
const PARENT: &str = "parent";

/// The fields to write.
#[derive(Default)]
pub(super) struct Plan {
    /// The whole new values.
    pub values: StoryValues,
    pub is_merged: bool,
}

pub(super) enum Planned {
    Go(Plan),
    /// Nothing may be sent.
    Not(Changed),
}

/// The new description, or the parts that the user didn't agree to lose.
enum Wanted {
    Document(Value),
    Drops(Vec<String>),
}

pub(super) fn plan(change: &StoryChange, now: &Now) -> Result<Planned, PortError> {
    let mut plan = Plan::default();
    let mut conflicts = Vec::new();
    for (id, after) in &change.after {
        let (before, there) = (old(change, id), now_of(now, id));
        let is_as_before = is_equal(id, before, there);
        if change.exact && !is_as_before {
            conflicts.push(conflict(id, now));
            continue;
        }
        let value = match id.as_str() {
            TEXT => match wanted(change, before, after)? {
                Wanted::Drops(names) => return Ok(Planned::Not(Changed::Drops(names))),
                Wanted::Document(mine) => {
                    let merged = merge(before, there, &mine);
                    let is_agreed = change.replaces.get(id).is_some_and(|x| is_same(x, there));
                    if !merged.conflicts.is_empty() && !is_agreed {
                        conflicts.push(in_text(there, &merged.conflicts));
                        continue;
                    }
                    plan.is_merged |= merged.has_theirs;
                    merged.document
                }
            },
            LABELS => with_labels(before, after, there),
            _ if is_as_before || after == there || change.replaces.get(id) == Some(there) => {
                after.clone()
            }
            _ => {
                conflicts.push(conflict(id, now));
                continue;
            }
        };
        if !is_equal(id, &value, there) {
            plan.values.insert(id.clone(), value);
        }
    }
    Ok(if conflicts.is_empty() {
        Planned::Go(plan)
    } else {
        Planned::Not(Changed::Conflict(conflicts))
    })
}

/// What Jira has of a change that was sent.
pub(super) fn landed(change: &StoryChange, now: &Now) -> Result<Landed, PortError> {
    let mut landed = Landed::default();
    for (id, after) in &change.after {
        let (before, there) = (old(change, id), now_of(now, id));
        landed.now.insert(id.clone(), there.clone());
        let (is_there, is_possible) = match id.as_str() {
            TEXT => match wanted(change, before, after)? {
                // Such a change was never sent.
                Wanted::Drops(_) => (false, true),
                Wanted::Document(mine) => {
                    let merged = merge(before, there, &mine);
                    let is_there = is_same(&merged.document, there);
                    (is_there, merged.conflicts.is_empty())
                }
            },
            LABELS => (
                is_equal(id, &with_labels(before, after, there), there),
                true,
            ),
            _ => (after == there, before == there),
        };
        let list = match (is_there, is_possible) {
            (true, _) => &mut landed.there,
            (false, true) => &mut landed.missing,
            (false, false) => &mut landed.other,
        };
        list.push(id.clone());
    }
    Ok(landed)
}

/// Whether two values of a field are the same for a reader.
pub(super) fn is_equal(id: &str, one: &Value, other: &Value) -> bool {
    match id {
        TEXT => is_same(one, other),
        LABELS => {
            let has_all = |one: &Value, other: &Value| list(one).all(|x| has(other, x));
            has_all(one, other) && has_all(other, one)
        }
        _ => one == other,
    }
}

fn old<'a>(change: &'a StoryChange, id: &str) -> &'a Value {
    change.before.get(id).unwrap_or(&Value::Null)
}

fn now_of<'a>(now: &'a Now, id: &str) -> &'a Value {
    now.values.get(id).unwrap_or(&Value::Null)
}

fn wanted(change: &StoryChange, before: &Value, after: &Value) -> Result<Wanted, PortError> {
    let Value::String(markdown) = after else {
        return Ok(Wanted::Document(after.clone()));
    };
    if before.is_null() {
        return Ok(Wanted::Document(adf::from_markdown(markdown)));
    }
    let refused = |why: String| PortError::Refused(why);
    let story = adf::open(before).map_err(|why| refused(why.to_string()))?;
    let problem = match story.close(markdown) {
        Ok(document) => return Ok(Wanted::Document(document)),
        Err(problem) => problem,
    };
    if !problem.can_be_confirmed() {
        return Err(refused(problem.to_string()));
    }
    let names = |parts: &[Placeholder]| parts.iter().map(ToString::to_string).collect::<Vec<_>>();
    let missing = names(&problem.missing);
    if !missing.iter().all(|name| change.drops.contains(name)) {
        return Ok(Wanted::Drops(missing));
    }
    let document = story.close_without(markdown, &problem.missing);
    let document = document.map_err(|why| refused(why.to_string()))?;
    Ok(Wanted::Document(document))
}

/// The labels of now with what the user added and without what the user removed.
fn with_labels(before: &Value, after: &Value, now: &Value) -> Value {
    let kept = list(now).filter(|label| !has(before, label) || has(after, label));
    let added = list(after).filter(|label| !has(before, label) && !has(now, label));
    json!(kept.chain(added).collect::<Vec<_>>())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn has(labels: &Value, label: &Value) -> bool {
    list(labels).any(|one| one == label)
}

fn conflict(id: &str, now: &Now) -> Conflict {
    let raw = &now.raw[id];
    let mut names = ["name", "displayName", "key"].iter();
    let name = names.find_map(|name| raw[*name].as_str());
    let there = now_of(now, id);
    let shown = match there {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(_) => list(there)
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    };
    Conflict {
        field: id.into(),
        now: there.clone(),
        theirs: if id == TEXT {
            String::new()
        } else {
            name.map_or(shown, String::from)
        },
        text: None,
    }
}

fn in_text(now: &Value, places: &[super::blocks::Place]) -> Conflict {
    let all = |part: fn(&super::blocks::Place) -> &Vec<Value>| {
        let texts = places.iter().map(|place| text(part(place)));
        texts.collect::<Vec<_>>().join("\n\n")
    };
    Conflict {
        field: TEXT.into(),
        now: now.clone(),
        theirs: all(|place| &place.theirs),
        text: Some((all(|place| &place.old), all(|place| &place.mine))),
    }
}

impl Plan {
    /// The request for all fields but an estimate that goes another way. `None`
    /// if there is nothing to send.
    pub fn body(&self, now: &Now, estimate: Option<&str>) -> Option<Value> {
        let (mut fields, mut update) = (Map::new(), Map::new());
        for (id, value) in &self.values {
            match (id.as_str(), value) {
                (ESTIMATE, _) => {
                    if let Some(field) = estimate {
                        fields.insert(field.into(), value.clone());
                    }
                }
                // Jira has no other way to take the epic away.
                (PARENT, Value::Null) => {
                    update.insert(id.clone(), json!([{"set": {"none": true}}]));
                }
                (LABELS, _) => {
                    let there = now_of(now, id);
                    let added = list(value).filter(|x| !has(there, x));
                    let added = added.map(|x| json!({ "add": x }));
                    let removed = list(there).filter(|x| !has(value, x));
                    let removed = removed.map(|x| json!({ "remove": x }));
                    update.insert(id.clone(), added.chain(removed).collect());
                }
                _ => {
                    fields.insert(id.clone(), value.clone());
                }
            }
        }
        let parts = [("fields", fields), ("update", update)];
        let parts = parts.into_iter().filter(|(_, part)| !part.is_empty());
        let body: Map<String, Value> = parts
            .map(|(name, part)| (name.to_string(), Value::Object(part)))
            .collect();
        (!body.is_empty()).then_some(Value::Object(body))
    }
}
