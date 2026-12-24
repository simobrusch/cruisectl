//! Finds what others wrote between our look at a story and our change of it.
//!
//! Jira can't be told to write only if nothing changed. But its history has the
//! texts that a change replaced.

use serde_json::Value;

use super::now::{History, Now};
use super::plan::Plan;
use crate::domain::{ESTIMATE, Replaced};
use crate::jira::wire::text;

/// `None` if the history doesn't tell all of it. `me` is the ID of the user.
pub(super) fn replaced(
    plan: &Plan,
    seen: &Now,
    history: &History,
    estimate: Option<&str>,
    me: &str,
) -> Option<Vec<Replaced>> {
    let entries = history.since(&seen.history)?;
    let whole = plan.values.keys().filter(|id| *id != "labels");
    let found = whole.filter_map(|id| {
        let name = if id == ESTIMATE { estimate? } else { id };
        in_field(&entries, id, name, me)
    });
    Some(found.collect())
}

/// The last text that our change of this field replaced without having seen it.
fn in_field(entries: &[&Value], id: &str, name: &str, me: &str) -> Option<Replaced> {
    let about = entries.iter().filter_map(|entry| {
        let mut items = entry["items"].as_array()?.iter();
        let item = items.find(|item| is_about(item, name))?;
        Some((*entry, item))
    });
    let about: Vec<(&Value, &Value)> = about.collect();
    let ours = about
        .iter()
        .rposition(|(entry, _)| entry["author"]["accountId"] == me)?;
    let (entry, item) = about[..ours].last()?;
    Some(Replaced {
        field: id.into(),
        who: text(&entry["author"]["displayName"]).unwrap_or_else(|| "Somebody".into()),
        text: item["toString"].as_str().unwrap_or_default().into(),
    })
}

/// Jira calls the parent differently in the history of older projects.
fn is_about(item: &Value, name: &str) -> bool {
    let is_named = |part: &str| item[part].as_str().is_some_and(|x| x == name);
    let names = ["IssueParentAssociation", "Epic Link", "Parent"];
    let is_parent = || names.iter().any(|name| item["field"] == *name);
    is_named("fieldId") || is_named("field") || name == "parent" && is_parent()
}
