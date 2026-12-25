//! Finds the answer in what the agent said last. `OpenCode` can't check its form, so we do.

use serde_json::{Map, Value};

use crate::agent::words::shown;
use crate::ai;

/// The last JSON object that has this form, safe to show.
pub(super) fn find(text: &str, shape: &Value) -> Option<Value> {
    let objects = ai::objects_in(text);
    let answer = objects.iter().rfind(|object| fits(object, shape));
    answer.map(shown)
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

    #[test]
    fn the_last_object_that_fits_is_the_answer() {
        let text = "First {\"steps\": [\"a\"], \"cannot\": null}, or better:\n```json\n\
                    {\"steps\": [\"b\\u001b\"], \"cannot\": \"no\"}\n```\nNot {\"steps\": 1}.";

        let answer = find(text, &shape());

        assert_eq!(answer, Some(json!({"steps": ["b"], "cannot": "no"})));
        assert_eq!(find("I am done.", &shape()), None);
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
