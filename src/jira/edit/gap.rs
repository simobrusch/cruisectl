//! Finds what others wrote between our look at a story and our change of it.
//!
//! Jira can't be told to write only if nothing changed. But its history has the
//! values that a change replaced. It is in another notation than the fields: a
//! description is there in Jira's old markup, so it can't be compared with ours.

use serde_json::Value;

use super::now::Now;
use crate::domain::{ESTIMATE, HistoryMark, Replaced, StoryValues, TEXT, TITLE};
use crate::jira::wire::text;

/// Labels are added and removed one by one, so they replace nothing.
const LABELS: &str = "labels";

/// A change that Jira has.
pub(super) struct Sent<'a> {
    /// What each of its fields got.
    pub values: &'a StoryValues,
    /// The ID of the field with the points.
    pub estimate: Option<&'a str>,
    /// The ID of the user.
    pub me: &'a str,
}

/// A part of an entry in the history that is about one field.
type Item<'a> = (&'a Value, &'a Value);

impl Sent<'_> {
    /// `None` if the history doesn't tell all of it for sure, also because it
    /// doesn't have this change yet. `mark` is how it was before.
    pub fn replaced(&self, mark: Option<&HistoryMark>, now: &Now) -> Option<Vec<Replaced>> {
        let mut whole = self.values.keys().filter(|id| *id != LABELS).peekable();
        if whole.peek().is_none() {
            return Some(Vec::new());
        }
        let entries = now.history.since(mark?)?;
        let mut found = Vec::new();
        for id in whole {
            found.extend(self.in_field(&entries, id)?);
        }
        Some(found)
    }

    /// The last value that our change of this field replaced without having seen
    /// it, if there is one. `None` if our change isn't there for sure.
    fn in_field(&self, entries: &[&Value], id: &str) -> Option<Vec<Replaced>> {
        let about = entries.iter();
        let about = about.filter_map(|entry| Some((*entry, self.item(entry, id)?)));
        let about: Vec<Item> = about.collect();
        let ours = self.ours(&about, id)?;
        let replaced = about[..ours].last().map(|(entry, item)| Replaced {
            field: id.into(),
            who: text(&entry["author"]["displayName"]).unwrap_or_else(|| "Somebody".into()),
            text: item["toString"].as_str().unwrap_or_default().into(),
        });
        Some(replaced.into_iter().collect())
    }

    /// Which of these entries is our change of the field. The same user can have
    /// changed it in the browser too, so there has to be just one that fits.
    fn ours(&self, about: &[Item], id: &str) -> Option<usize> {
        let fits = |least: Fit| {
            let all = about.iter().enumerate();
            let all = all.filter(|(_, (entry, _))| {
                entry["author"]["accountId"] == self.me && self.fit(entry, id) >= least
            });
            let all: Vec<usize> = all.map(|(at, _)| at).collect();
            all
        };
        match (&fits(Fit::Possible)[..], &fits(Fit::Whole)[..]) {
            ([one], _) | (_, [one]) => Some(*one),
            _ => None,
        }
    }

    /// How well this entry fits to our change. One request makes one entry with all
    /// its fields, but an estimate can go alone.
    fn fit(&self, entry: &Value, id: &str) -> Fit {
        if id != TEXT {
            let is_it = |item| is_value(id, &self.values[id], item);
            let is_it = self.item(entry, id).is_some_and(is_it);
            return if is_it { Fit::Possible } else { Fit::No };
        }
        let others = self.values.iter();
        let others = others.filter(|(id, _)| ![TEXT, LABELS, ESTIMATE].contains(&id.as_str()));
        let mut fit = Fit::Whole;
        for (id, value) in others {
            match self.item(entry, id) {
                None => fit = Fit::Possible,
                Some(item) if !is_value(id, value, item) => return Fit::No,
                Some(_) => {}
            }
        }
        fit
    }

    fn item<'a>(&self, entry: &'a Value, id: &str) -> Option<&'a Value> {
        let name = if id == ESTIMATE { self.estimate? } else { id };
        let mut items = entry["items"].as_array()?.iter();
        items.find(|item| is_about(item, name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    No,
    Possible,
    Whole,
}

/// Jira calls the parent differently in the history, without the ID of the field.
fn is_about(item: &Value, name: &str) -> bool {
    let is_named = |part: &str| item[part].as_str().is_some_and(|x| x == name);
    let names = ["IssueParentAssociation", "Epic Link", "Parent"];
    let is_parent = || names.iter().any(|name| item["field"] == *name);
    is_named("fieldId") || is_named("field") || name == "parent" && is_parent()
}

/// Whether the field got this value there.
fn is_value(id: &str, value: &Value, item: &Value) -> bool {
    let of = |part: &str| item[part].as_str().unwrap_or_default().trim();
    if value.is_null() {
        return of("toString").is_empty() && of("to").is_empty();
    }
    match id {
        TITLE => value
            .as_str()
            .is_some_and(|title| title.trim() == of("toString")),
        ESTIMATE => value
            .as_f64()
            .is_some_and(|x| of("toString").parse() == Ok(x)),
        "parent" => value["key"] == of("toString"),
        "assignee" => value["accountId"] == of("to"),
        _ => value["id"] == of("to"),
    }
}
