//! A work that this version has saved, as later versions will read it.
//!
//! Never change `saved_work.json`: works like it are in the databases of users.
//! If a type gets a new field, the file has to be read as before.

use serde_json::{Value, json};

use super::support::*;
use crate::domain::work::*;

const SAVED: &str = include_str!("saved_work.json");

/// Nothing can stand for one of these, so the user is asked if one is lost.
const NEEDED: [&str; 22] = [
    "phase",
    "hold",
    "step",
    "base",
    "head",
    "pushed",
    "pr",
    "open",
    "carried_out",
    "id",
    "tree",
    "name",
    "number",
    "repo",
    "run",
    "check",
    "error",
    "text",
    "point",
    "reason",
    "why",
    "sign",
];

fn saved() -> Value {
    serde_json::from_str(SAVED).expect("a saved work")
}

fn read(saved: &Value) -> Work {
    Work::read(&queued().place(), &saved.to_string())
}

fn asks(work: &Work) -> bool {
    matches!(&work.hold, Some(Hold::Needs(Need::NotReadable(_))))
}

/// The places of all structs in it, but not those of enums, which have the name
/// of the case as their only key.
fn structs(value: &Value, place: &str) -> Vec<String> {
    let is_case = |name: &String| name.starts_with(char::is_uppercase);
    let (is_struct, inner): (bool, Vec<(String, &Value)>) = match value {
        Value::Object(fields) => {
            let inner = fields.iter().map(|(name, value)| (name.clone(), value));
            (!fields.keys().any(is_case), inner.collect())
        }
        Value::Array(all) => {
            let inner = all.iter().enumerate();
            (
                false,
                inner.map(|(nth, value)| (nth.to_string(), value)).collect(),
            )
        }
        _ => (false, Vec::new()),
    };
    let inner = inner
        .into_iter()
        .flat_map(|(name, value)| structs(value, &format!("{place}/{name}")));
    is_struct
        .then(|| place.to_owned())
        .into_iter()
        .chain(inner)
        .collect()
}

fn fields<'a>(value: &'a mut Value, place: &str) -> &'a mut serde_json::Map<String, Value> {
    let found = value.pointer_mut(place).expect("a place");
    found.as_object_mut().expect("a struct")
}

#[test]
fn a_saved_work_is_read_and_nothing_is_lost() {
    let work = read(&saved());
    assert!(!asks(&work), "{:?}", work.hold);
    let again = serde_json::to_value(&work).expect("write");
    for (name, value) in saved().as_object().expect("a work") {
        assert_kept(value, &again[name], name);
    }
}

#[test]
fn a_new_field_in_any_struct_changes_nothing() {
    let places = structs(&saved(), "");
    assert!(places.len() > 20, "{places:?}");
    for place in places {
        let mut newer = saved();
        fields(&mut newer, &place).insert("mood".into(), json!({"New": 1}));
        assert_eq!(read(&newer), read(&saved()), "{place}");
    }
}

#[test]
fn a_missing_field_in_any_struct_is_no_question_and_the_rest_stays() {
    let mut unexpected = Vec::new();
    for place in structs(&saved(), "") {
        let names: Vec<String> = fields(&mut saved(), &place).keys().cloned().collect();
        let is_place =
            |name: &str| place.is_empty() && ["id", "story", "repo", "branch"].contains(&name);
        for name in names.iter().filter(|name| !is_place(name)) {
            let mut older = saved();
            fields(&mut older, &place).remove(name);
            let work = read(&older);
            let context = format!("{place}/{name}");
            if NEEDED.contains(&name.as_str()) && asks(&work) {
                continue;
            }
            if asks(&work) {
                unexpected.push(context);
                continue;
            }
            assert_rest_is_kept(&work, &format!("{context}/"));
        }
    }
    assert_eq!(unexpected, Vec::<String>::new());
}

/// All that was saved is still there. A struct can have new fields beside it.
fn assert_kept(saved: &Value, read: &Value, place: &str) {
    match (saved, read) {
        (Value::Object(old), Value::Object(new)) => {
            for (name, value) in old {
                let new = new.get(name).unwrap_or(&Value::Null);
                assert_kept(value, new, &format!("{place}/{name}"));
            }
        }
        (Value::Array(old), Value::Array(new)) => {
            assert_eq!(new.len(), old.len(), "{place}");
            for (old, new) in old.iter().zip(new) {
                assert_kept(old, new, place);
            }
        }
        _ => assert_eq!(read, saved, "{place}"),
    }
}

/// All fields of the work but the one with this place are as they were saved.
fn assert_rest_is_kept(work: &Work, place: &str) {
    let changed = place.split('/').nth(1).expect("a field");
    let read = serde_json::to_value(work).expect("write");
    for (name, value) in saved().as_object().expect("a work") {
        // Without the files, nobody knows what is carried out.
        let depends = ["carried_out", "open", "begun"].contains(&name.as_str());
        if name != changed && !(changed == "files" && depends) {
            assert_kept(value, &read[name], &format!("{name} without {place}"));
        }
    }
}

#[test]
fn counts_that_are_missing_are_used_up() {
    let mut older = saved();
    for (place, name) in [("", "round"), ("/counts", "reviews"), ("/counts", "merges")] {
        fields(&mut older, place).remove(name);
    }
    fields(&mut older, "").remove("next_order");
    let work = read(&older);
    assert_eq!(work.round, ROUNDS);
    assert_eq!((work.counts.reviews, work.counts.merges), (REVIEWS, MERGES));
    assert_eq!(work.counts.steps, read(&saved()).counts.steps);
    assert!(work.next_order > OrderId(1000), "a number comes twice");
}
