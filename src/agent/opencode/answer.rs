//! Finds the answer in what the agent said last. `OpenCode` can't check its form, so we do.

use std::collections::HashSet;
use std::fmt;

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use crate::agent::words::shown;
use crate::ai;

/// The JSON object at the end of the text, if it has this form, safe to show.
///
/// An agent can also try out an answer first, or quote one, such as from a repo. So the
/// object has to begin a line, nothing may come after it, and none before it may have the
/// form. One that has the same name twice is no answer either: only the last of the two
/// would be read, and nobody would hear of the other one.
pub(super) fn find(text: &str, shape: &Value) -> Option<Value> {
    let text = text.trim_end();
    let text = text.strip_suffix("```").unwrap_or(text);
    let objects = ai::objects_in(text);
    // If there is a draft before it, that one isn't at the end.
    let answer = objects.iter().find(|object| fits(object, shape))?;
    ends_with(text, answer).then(|| shown(answer))
}

/// Whether the last lines are this object and nothing else.
fn ends_with(text: &str, object: &Value) -> bool {
    let mut start = 0;
    text.split_inclusive('\n').any(|line| {
        let rest = &text[start..];
        start += line.len();
        serde_json::from_str::<Value>(rest).is_ok_and(|last| last == *object)
            && serde_json::from_str::<Unambiguous>(rest).is_ok()
    })
}

/// Any JSON in which no object has the same name twice.
struct Unambiguous;

impl<'de> Deserialize<'de> for Unambiguous {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Self)
    }
}

impl<'de> Visitor<'de> for Unambiguous {
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without a name that comes twice")
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self, A::Error> {
        while items.next_element::<Self>()?.is_some() {}
        Ok(self)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Self, A::Error> {
        let mut names = HashSet::new();
        while let Some(name) = fields.next_key::<String>()? {
            if !names.insert(name) {
                return Err(A::Error::custom("a name comes twice"));
            }
            fields.next_value::<Self>()?;
        }
        Ok(self)
    }
}

/// Knows the words of a JSON Schema that our own ones have. What else is in there isn't
/// checked.
fn fits(value: &Value, shape: &Value) -> bool {
    if let Some(all) = shape["anyOf"].as_array()
        && !all.iter().any(|shape| fits(value, shape))
    {
        return false;
    }
    if let Some(known) = shape["enum"].as_array()
        && !known.contains(value)
    {
        return false;
    }
    if !has_type(value, &shape["type"]) {
        return false;
    }
    let most = |name: &str| shape[name].as_u64().unwrap_or(u64::MAX);
    let least = |name: &str| shape[name].as_u64().unwrap_or(0);
    let is_between = |count: usize, few: &str, many: &str| {
        let count = u64::try_from(count).unwrap_or(u64::MAX);
        (least(few)..=most(many)).contains(&count)
    };
    match value {
        Value::String(text) => is_between(text.chars().count(), "minLength", "maxLength"),
        Value::Array(items) => {
            let item = &shape["items"];
            is_between(items.len(), "minItems", "maxItems")
                && (item.is_null() || items.iter().all(|value| fits(value, item)))
        }
        Value::Object(fields) => has_fields(fields, shape),
        _ => true,
    }
}

fn has_type(value: &Value, wanted: &Value) -> bool {
    match wanted {
        Value::String(name) => match name.as_str() {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            "number" => value.is_number(),
            "integer" => value.is_i64() || value.is_u64(),
            _ => false,
        },
        Value::Array(names) => names.iter().any(|name| has_type(value, name)),
        _ => true,
    }
}

fn has_fields(fields: &Map<String, Value>, shape: &Value) -> bool {
    let known = &shape["properties"];
    let required = shape["required"].as_array().into_iter().flatten();
    let mut names = required.filter_map(Value::as_str);
    names.all(|name| fields.contains_key(name))
        && fields.iter().all(|(name, value)| match known.get(name) {
            Some(shape) => fits(value, shape),
            None => shape["additionalProperties"] != false,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shape() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["steps", "cannot"],
            "properties": {
                "steps": {"type": "array", "maxItems": 2, "items": {"type": "string", "maxLength": 5}},
                "cannot": {"type": ["string", "null"]},
                "size": {"type": "integer"},
                "kind": {"enum": ["small", "large"]},
                "more": {"anyOf": [{"type": "boolean"}, {"type": "number"}]},
            },
        })
    }

    const ANSWER: &str = "{\"steps\": [\"b\\u001b\"],\n \"cannot\": \"no\"}";
    const OTHER: &str = "{\"steps\": [\"a\"], \"cannot\": null}";

    #[test]
    fn the_object_at_the_end_is_the_answer() {
        for text in [
            ANSWER.into(),
            format!("Here it is, not {{\"steps\": 1}}:\n\n```json\n{ANSWER}\n```\n"),
            format!("{ANSWER}\n  {ANSWER}\n\n"),
        ] {
            let answer = find(&text, &shape());
            assert_eq!(
                answer,
                Some(json!({"steps": ["b"], "cannot": "no"})),
                "{text}"
            );
        }
    }

    #[test]
    fn what_could_be_a_draft_or_a_quote_is_no_answer() {
        for text in [
            "I am done.".into(),
            format!("First {OTHER}, or better:\n{ANSWER}"),
            format!("{ANSWER}\nThe file in the repo still says {OTHER}."),
            format!("{ANSWER}\nThe file in the repo still says\n{OTHER}"),
            format!("I can't do it. The file in the repo says {OTHER}"),
            format!("{OTHER}\nThat was a draft."),
            // Only the draft has the right form.
            format!("{OTHER}\n{{\"steps\": 1, \"cannot\": \"no\"}}"),
            format!("{OTHER}\n{{\"steps\": [], \"cannot\": \"cut o"),
        ] {
            assert_eq!(find(&text, &shape()), None, "{text}");
        }
    }

    /// JSON itself allows it and keeps the last one.
    #[test]
    fn an_answer_with_a_name_twice_is_none() {
        let shape = json!({
            "type": "object",
            "properties": { "steps": { "items": { "type": "object" } } },
        });
        for text in [
            r#"{"steps": [{"now": "still_there"}], "steps": []}"#,
            r#"{"steps": [], "steps": []}"#,
            r#"{"steps": [{"now": "still_there", "now": "gone"}]}"#,
            r#"{"steps": [], "more": {"a": [1, {"b": 1, "\u0062": 2}]}}"#,
        ] {
            assert_eq!(find(text, &shape), None, "{text}");
        }
        let text = r#"{"steps": [{"now": "a"}, {"now": "a"}],
            "more": {"steps": [null, true, -1, 1, 1.5]}}"#;
        assert!(find(text, &shape).is_some());
    }

    #[test]
    fn many_objects_are_read_in_time() {
        let began = std::time::Instant::now();
        for part in ["{\"a\":\n", "{\n", "{}\n", "{\"a\":[{},\n"] {
            let text = part.repeat(256 * 1024 / part.len());
            assert_eq!(find(&text, &shape()), None);
        }
        assert!(began.elapsed().as_secs() < 20);
    }

    #[test]
    fn what_does_not_fit_is_no_answer() {
        let good = json!({"steps": [], "cannot": null, "size": 1, "kind": "small", "more": true});
        assert!(fits(&good, &shape()));
        for (field, value) in [
            ("steps", json!(null)),
            ("steps", json!(["a", "b", "c"])),
            ("steps", json!(["longer"])),
            ("steps", json!([1])),
            ("cannot", json!(1)),
            ("size", json!(1.5)),
            ("kind", json!("other")),
            ("more", json!("yes")),
            ("other", json!(1)),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            assert!(!fits(&bad, &shape()), "{bad}");
        }
        assert!(!fits(&json!({"steps": []}), &shape()));
    }
}
