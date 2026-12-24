//! Answers of GraphQL, which can be right in one part and wrong in another.

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::error::{Failed, unreadable};
use super::found::{Denied, Found, Missing};
use super::line::is_about_limit;
use crate::http::text::presentable;
use crate::secrets::Secret;

/// The types of errors that mean no.
const REFUSALS: &[&str] = &[
    "FORBIDDEN",
    "INSUFFICIENT_SCOPES",
    "NOT_FOUND",
    "STALE_DATA",
    "UNPROCESSABLE",
];
/// The codes for a text that GitHub never ran because it is wrong.
const NEVER_RUN: &[&str] = &[
    "argumentLiteralsIncompatible",
    "argumentNotAccepted",
    "missingRequiredArguments",
    "missingRequiredInputObjectAttribute",
    "selectionMismatch",
    "undefinedField",
    "undefinedType",
    "variableMismatch",
    "variableNotDefined",
    "variableNotUsed",
    "variableRequiresValidType",
];

/// Why there is no data.
#[derive(Debug)]
pub(super) enum Trouble {
    /// The caller knows for how long.
    Limit,
    Other(Failed),
}

/// Whether this text can only ask. Everything else must not be sent twice.
pub(super) fn is_question(query: &str) -> bool {
    let start = query.trim_start();
    start.starts_with("query") || start.starts_with('{')
}

/// The variables with half as many items per page, if there is something to halve.
pub(super) fn halved(variables: &Value) -> Option<Value> {
    let half = variables["first"].as_u64().filter(|first| *first > 1)? / 2;
    let mut smaller = variables.clone();
    smaller["first"] = half.into();
    Some(smaller)
}

/// Reads the answer to a question. `sso` is what the headers say about a login
/// through the organization, and `is_cut` whether they say that something is left
/// out.
pub(super) fn answer<T: DeserializeOwned>(
    body: &[u8],
    sso: Option<&Failed>,
    is_cut: bool,
    secrets: &[Secret],
) -> Result<Found<T>, Trouble> {
    let unreadable = || Trouble::Other(unreadable());
    let (data, errors) = parts(body).ok_or_else(unreadable)?;
    // Whatever this is, it says that something is wrong.
    let errors = errors.ok_or_else(unreadable)?;
    if errors.iter().any(is_limit) {
        return Err(Trouble::Limit);
    }
    let denied = denied(&errors, sso, secrets);
    match serde_json::from_value(data) {
        Ok(data) if denied.is_empty() => Ok(Found::new(data, is_cut.then_some(Missing::Items))),
        Ok(data) => Ok(Found::Part(data, Missing::Denied(denied))),
        // The errors explain best why something is missing.
        Err(_) => {
            let first = denied.into_iter().next().map(|denied| denied.why);
            Err(first.map_or_else(unreadable, Trouble::Other))
        }
    }
}

/// What became of a change.
#[derive(Debug)]
pub(super) struct Changed {
    /// Whether GitHub wants a pause, which it can also say after it made the change.
    pub is_limit: bool,
    pub result: Result<Found<Value>, Failed>,
}

/// Reads the answer to a change. An error beside a result doesn't take the change
/// back, so it was made if there is any result. Otherwise it was only surely not
/// made if GitHub gives reasons, and all of them are known.
pub(super) fn result(body: &[u8], sso: Option<&Failed>, secrets: &[Secret]) -> Changed {
    let (data, errors) = parts(body).unwrap_or_default();
    let is_known = errors.is_some();
    let errors = errors.unwrap_or_default();
    let mut denied = denied(&errors, sso, secrets);
    let is_certain = !errors.is_empty() && errors.iter().all(is_refusal);
    let mut results = data.as_object().into_iter().flatten();
    let result = if results.any(|(_, result)| !result.is_null()) {
        if !is_known {
            let (path, why) = (String::new(), unreadable());
            denied.push(Denied { path, why });
        }
        let missing = (!denied.is_empty()).then_some(Missing::Denied(denied));
        Ok(Found::new(data, missing))
    } else if is_certain {
        Err(denied.swap_remove(0).why)
    } else {
        let words = denied
            .into_iter()
            .next()
            .map(|denied| denied.why.to_string());
        let words = words.unwrap_or_else(|| "GitHub's answer got lost.".into());
        Err(Failed::NoAnswer(words))
    };
    Changed {
        is_limit: errors.iter().any(is_limit),
        result,
    }
}

/// The data and the errors. The errors are `None` if they have an unknown form.
fn parts(body: &[u8]) -> Option<(Value, Option<Vec<Value>>)> {
    let body = serde_json::from_slice(body).ok()?;
    let Value::Object(mut body) = body else {
        return None;
    };
    let errors = match body.remove("errors") {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(errors)) => Some(errors),
        Some(_) => None,
    };
    Some((body.remove("data").unwrap_or_default(), errors))
}

fn denied(errors: &[Value], sso: Option<&Failed>, secrets: &[Secret]) -> Vec<Denied> {
    let denied = errors.iter().map(|error| Denied {
        path: path(error, secrets),
        why: why(error, sso, secrets),
    });
    denied.collect()
}

/// Whether GitHub surely made nothing because of this. It has more errors than it
/// lists anywhere, and some come after half of the work. A longer path leads into a
/// result, which GitHub only reads after the change ran. A variable with a wrong
/// value is our own mistake and has no known code, so it counts as unclear.
fn is_refusal(error: &Value) -> bool {
    if error["path"].as_array().is_some_and(|path| path.len() > 1) {
        return false;
    }
    let is_known = error["type"]
        .as_str()
        .is_some_and(|kind| REFUSALS.contains(&kind));
    let is_wrong = error["extensions"]["code"]
        .as_str()
        .is_some_and(|code| NEVER_RUN.contains(&code));
    is_known || is_wrong || is_limit(error) || wants_sso(error)
}

fn is_limit(error: &Value) -> bool {
    let message = error["message"].as_str().unwrap_or_default();
    error["type"] == "RATE_LIMITED" || is_about_limit(message)
}

fn wants_sso(error: &Value) -> bool {
    let message = error["message"].as_str().unwrap_or_default();
    error["extensions"]["saml_failure"] == true || message.contains("SAML")
}

fn path(error: &Value, secrets: &[Secret]) -> String {
    let part = |part: &Value| part.as_str().map_or_else(|| part.to_string(), String::from);
    let parts = error["path"].as_array().into_iter().flatten().map(part);
    presentable(&parts.collect::<Vec<_>>().join("."), secrets)
}

fn why(error: &Value, sso: Option<&Failed>, secrets: &[Secret]) -> Failed {
    let words = presentable(error["message"].as_str().unwrap_or_default(), secrets);
    let words = if words.is_empty() {
        "GitHub gives no reason".into()
    } else {
        words
    };
    match error["type"].as_str() {
        _ if wants_sso(error) => sso.cloned().unwrap_or(Failed::Sso { link: None }),
        Some("NOT_FOUND") => Failed::NotFound,
        Some("FORBIDDEN" | "INSUFFICIENT_SCOPES") => Failed::MissingRight { needs: words },
        Some("STALE_DATA") => Failed::Conflict(words),
        // Its own problems have no type. Nobody knows how far it came.
        None if words.starts_with("Something went wrong") => Failed::NoAnswer(words),
        _ => Failed::Refused(words),
    }
}
