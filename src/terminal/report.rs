//! What a program says about itself, after the
//! [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status):
//! pairs such as `state=blocked:kind=permission`.
//!
//! It is only good for showing. Any program can claim anything.

use base64::Engine;
use serde::{Deserialize, Serialize};

use super::filter::BASE64;
use crate::clean::clean;

/// The whole sequence, with the four bytes around it.
const MAX_REPORT: usize = 4096 - 4;
const MAX_KEY: usize = 16;
const MAX_MESSAGE: usize = 2732;
const MAX_TITLE: usize = 256;
const MAX_ID: usize = 128;
const MAX_SEGMENT: usize = 32;
const MAX_DEPTH: usize = 8;

/// Replaces the one before with the same ID. None of them ends a session, not
/// even `Done` or `Error`: only the end of the program does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Which part of the program this is about, such as `build/test`. Empty
    /// for the program itself.
    pub id: String,
    pub status: Status,
    /// One line, or empty.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Idle,
    Working,
    Blocked(Blocked),
    Done,
    Error,
    /// Forget this part and all below it. Without an ID, forget everything.
    Clear,
}

/// What the user has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blocked {
    Unknown,
    Permission,
    Question,
    Login,
}

impl Report {
    pub(super) fn clear_all() -> Self {
        Self {
            id: String::new(),
            status: Status::Clear,
            message: String::new(),
        }
    }
}

/// `None` if any part breaks a rule: half a report could say something else.
pub(super) fn read(text: &str) -> Option<Report> {
    if text.len() + "7501;".len() > MAX_REPORT {
        return None;
    }
    let pairs = || text.split(':').filter_map(pair);
    if pairs().any(|(key, _)| key.len() > MAX_KEY) {
        return None;
    }
    let value = |name| pairs().rfind(|(key, _)| *key == name);
    let value = |name| value(name).map(|(_, value)| value);
    let status = status(value("state")?, value("kind"))?;
    let id = value("id").unwrap_or_default();
    if value("id").is_some() && !is_id(id) {
        return None;
    }
    // Not shown, but a report with a bad title isn't valid either.
    decoded(value("title").unwrap_or_default(), MAX_TITLE)?;
    Some(Report {
        id: id.to_owned(),
        status,
        message: decoded(value("msg").unwrap_or_default(), MAX_MESSAGE)?,
    })
}

fn pair(text: &str) -> Option<(&str, &str)> {
    let (key, value) = text.split_once('=')?;
    let (key, value) = (key.trim(), value.trim());
    let is_key = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_lowercase());
    let fits = |c: char| c.is_ascii_alphanumeric() || "_.,+/=-".contains(c);
    (is_key && value.chars().all(fits)).then_some((key, value))
}

fn status(state: &str, kind: Option<&str>) -> Option<Status> {
    Some(match state {
        "idle" => Status::Idle,
        "working" => Status::Working,
        "blocked" => Status::Blocked(match kind {
            Some("permission") => Blocked::Permission,
            Some("question") => Blocked::Question,
            Some("auth") => Blocked::Login,
            _ => Blocked::Unknown,
        }),
        "done" => Status::Done,
        "error" => Status::Error,
        "clear" => Status::Clear,
        _ => return None,
    })
}

fn is_id(id: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || "_.+-".contains(c);
    let is_segment =
        |segment: &str| (1..=MAX_SEGMENT).contains(&segment.len()) && segment.chars().all(fits);
    id.len() <= MAX_ID && id.split('/').count() <= MAX_DEPTH && id.split('/').all(is_segment)
}

fn decoded(encoded: &str, limit: usize) -> Option<String> {
    if encoded.len() > limit {
        return None;
    }
    let text = String::from_utf8(BASE64.decode(encoded).ok()?).ok()?;
    (!text.contains(char::is_control)).then(|| clean(&text))
}

#[cfg(test)]
mod tests;
