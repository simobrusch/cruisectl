//! The shape an answer must have. Its names are fixed in our code, so a schema
//! never holds anything confidential and may be an argument.

use serde_json::{Map, Value, json};

/// Jira takes no longer texts.
const LONGEST_TEXT: usize = 32_767;

#[derive(Clone)]
pub enum Shape {
    Text {
        /// In characters.
        most: usize,
    },
    OneOf(&'static [&'static str]),
    Flag,
    List {
        item: Box<Shape>,
        most: usize,
    },
    Object(Vec<Field>),
}

#[derive(Clone)]
pub struct Field {
    pub name: &'static str,
    /// Tells the model what belongs in here.
    pub meaning: &'static str,
    pub shape: Shape,
    pub is_required: bool,
}

impl Shape {
    /// The same as a JSON Schema.
    pub fn schema(&self) -> Value {
        match self {
            Self::Text { most } => json!({"type": "string", "maxLength": longest(*most)}),
            Self::OneOf(words) => json!({"type": "string", "enum": words}),
            Self::Flag => json!({"type": "boolean"}),
            Self::List { item, most } => {
                json!({"type": "array", "maxItems": most, "items": item.schema()})
            }
            Self::Object(fields) => {
                let required = fields.iter().filter(|field| field.is_required);
                let properties = fields
                    .iter()
                    .map(|field| (field.name.into(), field.schema()));
                json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": required.map(|field| field.name).collect::<Vec<_>>(),
                    "properties": properties.collect::<Map<String, Value>>(),
                })
            }
        }
    }

    /// The problem names only our own fields: what else is in the answer may be
    /// confidential.
    pub(super) fn check(&self, value: &Value) -> Result<(), String> {
        self.check_at("", value)
    }

    fn check_at(&self, place: &str, value: &Value) -> Result<(), String> {
        let problem = |text: &str| match place {
            "" => Err(format!("the answer {text}")),
            _ => Err(format!("`{place}` {text}")),
        };
        match (self, value) {
            (Self::Text { most }, Value::String(text)) => {
                let most = longest(*most);
                if text.chars().count() > most {
                    return problem(&format!("is longer than {most} characters"));
                }
                Ok(())
            }
            (Self::OneOf(words), Value::String(text)) if words.contains(&text.as_str()) => Ok(()),
            (Self::Flag, Value::Bool(_)) => Ok(()),
            (Self::List { most, .. }, Value::Array(items)) if items.len() > *most => {
                problem(&format!("has more than {most} entries"))
            }
            (Self::List { item, .. }, Value::Array(items)) => {
                let mut places = items.iter().enumerate();
                places.try_for_each(|(index, value)| {
                    item.check_at(&format!("{place}[{index}]"), value)
                })
            }
            (Self::Object(fields), Value::Object(values)) => {
                let is_known = |name: &String| fields.iter().any(|field| field.name == name);
                if !values.keys().all(is_known) {
                    return problem("has a field that isn't in the schema");
                }
                fields
                    .iter()
                    .try_for_each(|field| field.check_in(place, values))
            }
            _ => problem(&self.wish()),
        }
    }

    fn wish(&self) -> String {
        match self {
            Self::Text { .. } => "must be a text".into(),
            Self::OneOf(words) => format!("must be one of: {}", words.join(", ")),
            Self::Flag => "must be true or false".into(),
            Self::List { .. } => "must be a list".into(),
            Self::Object(_) => "must be an object".into(),
        }
    }
}

impl Field {
    fn schema(&self) -> Value {
        let mut schema = self.shape.schema();
        if !self.meaning.is_empty() {
            schema["description"] = json!(self.meaning);
        }
        schema
    }

    fn check_in(&self, place: &str, values: &Map<String, Value>) -> Result<(), String> {
        let place = match place {
            "" => self.name.to_string(),
            _ => format!("{place}.{}", self.name),
        };
        match values.get(self.name) {
            Some(value) => self.shape.check_at(&place, value),
            None if self.is_required => Err(format!("`{place}` is missing")),
            None => Ok(()),
        }
    }
}

fn longest(most: usize) -> usize {
    most.min(LONGEST_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> Shape {
        let text = |most| Shape::Text { most };
        let field = |name, shape, is_required| Field {
            name,
            meaning: "",
            shape,
            is_required,
        };
        let story = Shape::Object(vec![
            field("title", text(5), true),
            field("kind", Shape::OneOf(&["story", "bug"]), false),
            field("ready", Shape::Flag, false),
        ]);
        let stories = Shape::List {
            item: Box::new(story),
            most: 2,
        };
        Shape::Object(vec![field("stories", stories, true)])
    }

    #[test]
    fn what_fits_is_accepted() {
        let fitting = [
            json!({"stories": []}),
            json!({"stories": [{"title": "Größe"}]}),
            json!({"stories": [{"title": "", "kind": "bug", "ready": true}, {"title": "b"}]}),
        ];
        for value in fitting {
            assert_eq!(shape().check(&value), Ok(()), "{value}");
        }
    }

    #[test]
    fn what_does_not_fit_is_named_by_its_place() {
        let cases = [
            (json!([]), "the answer must be an object"),
            (json!({}), "`stories` is missing"),
            (json!({"stories": "a"}), "`stories` must be a list"),
            (
                json!({"stories": [{"title": "a"}, {"title": 1}]}),
                "`stories[1].title` must be a text",
            ),
            (
                json!({"stories": [{"title": "longer"}]}),
                "`stories[0].title` is longer than 5 characters",
            ),
            (
                json!({"stories": [{"title": "a", "kind": "epic"}]}),
                "`stories[0].kind` must be one of: story, bug",
            ),
            (
                json!({"stories": [{"title": "a", "ready": "yes"}]}),
                "`stories[0].ready` must be true or false",
            ),
            (
                json!({"stories": [{}, {}, {}]}),
                "`stories` has more than 2 entries",
            ),
        ];
        for (value, problem) in cases {
            assert_eq!(shape().check(&value), Err(problem.to_string()), "{value}");
        }
    }

    #[test]
    fn an_unknown_field_is_refused_without_its_name() {
        let value = json!({"stories": [{"title": "a", "PAY-1 is secret": 1}]});

        let problem = shape().check(&value).expect_err("unknown");

        assert_eq!(problem, "`stories[0]` has a field that isn't in the schema");
    }

    #[test]
    fn the_schema_says_the_same() {
        let schema = shape().schema();

        assert_eq!(schema["additionalProperties"], json!(false));
        assert_eq!(schema["required"], json!(["stories"]));
        let list = &schema["properties"]["stories"];
        assert_eq!(
            (&list["type"], &list["maxItems"]),
            (&json!("array"), &json!(2))
        );
        let story = &list["items"];
        assert_eq!(story["required"], json!(["title"]));
        let fields = &story["properties"];
        assert_eq!(fields["title"], json!({"type": "string", "maxLength": 5}));
        assert_eq!(
            fields["kind"],
            json!({"type": "string", "enum": ["story", "bug"]})
        );
        assert_eq!(fields["ready"], json!({"type": "boolean"}));
    }

    #[test]
    fn no_text_may_be_longer_than_jira_takes() {
        let shape = Shape::Text { most: usize::MAX };

        assert_eq!(shape.schema()["maxLength"], json!(LONGEST_TEXT));
        assert!(shape.check(&json!("a".repeat(LONGEST_TEXT))).is_ok());
        assert!(shape.check(&json!("a".repeat(LONGEST_TEXT + 1))).is_err());
    }
}
