//! Picks values out of Jira's answers. Any of them may be missing or have
//! another type, and then the rest must still be usable.

use jiff::Timestamp;
use serde_json::Value;

use crate::clean::clean;
use crate::domain::IssueId;
use crate::ports::PortError;

/// A text or a number, cleaned. `None` if it's empty.
pub(super) fn text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => clean(text).trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

pub(super) fn number(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => text.parse().ok(),
        value => value.as_u64(),
    }
}

pub(super) fn time(value: &Value) -> Option<Timestamp> {
    value.as_str()?.parse().ok()
}

/// The ID becomes a part of addresses and queries, so only digits are allowed.
pub(super) fn issue_id(issue: &Value) -> Option<IssueId> {
    number(&issue["id"]).map(|id| IssueId(id.to_string()))
}

/// The list at this place. It has to be there: without it the answer isn't an
/// empty one.
pub(super) fn list(answer: &mut Value, place: &str) -> Result<Vec<Value>, PortError> {
    match answer.pointer_mut(place).map(Value::take) {
        Some(Value::Array(list)) => Ok(list),
        _ => Err(unexpected()),
    }
}

pub(super) fn unexpected() -> PortError {
    PortError::Other(
        "Jira's answer has an unexpected form. Try again later, \
         or look for a newer version of cruisectl."
            .into(),
    )
}

/// Whether nothing else has to be asked after this error.
pub(super) fn ends_all(error: &PortError) -> bool {
    matches!(
        error,
        PortError::Login { .. } | PortError::Busy { .. } | PortError::Offline
    )
}
