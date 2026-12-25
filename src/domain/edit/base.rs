//! What a story had at one moment.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::TEXT;

/// What a story has, by the ID of the field: values as
/// [`FormField::value`](crate::domain::FormField::value) makes them, and `null`
/// for nothing. The description is the document of Jira.
pub type StoryValues = BTreeMap<String, Value>;

/// The fields of a story, all read at the same moment. The description is there
/// twice, as the document of Jira and as the Markdown made from it. Those two
/// can't be set apart: with the Markdown of another document, a change would
/// delete what only one of them has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Base {
    values: StoryValues,
    text: String,
}

impl Base {
    /// `text` has to be the description in `values` as Markdown, or what stands
    /// for one that can't be edited here.
    pub fn new(values: StoryValues, text: String) -> Self {
        Self { values, text }
    }

    pub fn values(&self) -> &StoryValues {
        &self.values
    }

    /// `null` if there is nothing.
    pub fn get(&self, id: &str) -> &Value {
        self.values.get(id).unwrap_or(&Value::Null)
    }

    /// The description as Markdown.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The same with this field of another moment, and all that belongs to it.
    #[must_use]
    pub fn with(self, id: &str, other: &Self) -> Self {
        let mut values = self.values;
        values.remove(id);
        values.extend(
            other
                .values
                .get(id)
                .map(|value| (id.to_string(), value.clone())),
        );
        let text = if id == TEXT {
            other.text.clone()
        } else {
            self.text
        };
        Self { values, text }
    }
}
