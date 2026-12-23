//! The token for Jira, which belongs to one account.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{Secret, SecretError, choose};
use crate::cli::Service;
use crate::config::JiraConfig;

/// Where a token for an account comes from, if there is one.
#[derive(Debug)]
pub enum JiraToken {
    Stored(Secret),
    /// From the environment.
    Variable(Secret),
    /// The keyring only has one for another site or email.
    Foreign,
    Missing,
}

/// What the keyring keeps. Without the account, a token could go to whatever
/// site the settings name later.
#[derive(Deserialize, Serialize)]
struct Entry<'a> {
    #[serde(borrow)]
    site: Cow<'a, str>,
    #[serde(borrow)]
    email: Cow<'a, str>,
    #[serde(borrow)]
    token: Cow<'a, str>,
}

pub(crate) fn entry(jira: &JiraConfig, token: &Secret) -> Secret {
    let entry = Entry {
        site: (&*jira.site).into(),
        email: (&*jira.email).into(),
        token: token.expose().into(),
    };
    let text = written(&entry);
    Secret::new(str::from_utf8(&text).expect("JSON is UTF-8"))
}

/// Enough for the entry, however it has to be written.
fn room(entry: &Entry) -> usize {
    // The longest form of a character is `\u0001`, for one byte.
    let texts = entry.site.len() + entry.email.len() + entry.token.len();
    texts * 6 + 64
}

/// The buffer never grows, which would leave pieces of the token behind.
fn written(entry: &Entry) -> Zeroizing<Vec<u8>> {
    let mut text = Zeroizing::new(Vec::with_capacity(room(entry)));
    serde_json::to_writer(&mut *text, entry).expect("texts are valid JSON");
    text
}

/// `None` if it is for another account, or in the form of an old version, of
/// which nobody knows the account.
fn token_in(entry: &Secret, jira: &JiraConfig) -> Option<Secret> {
    let entry: Entry = serde_json::from_str(entry.expose()).ok()?;
    let is_mine = entry.site.eq_ignore_ascii_case(&jira.site)
        && entry.email.eq_ignore_ascii_case(&jira.email);
    is_mine.then(|| Secret::new(&entry.token))
}

/// The token for this account: the one from the keyring, then the one in the
/// environment. The caller vouches that the user means this account, since the
/// variable doesn't name one.
pub fn token_for(
    jira: &JiraConfig,
    stored: Result<Option<Secret>, SecretError>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<JiraToken, SecretError> {
    let has_entry = matches!(stored, Ok(Some(_)));
    let mine = stored.map(|entry| entry.and_then(|entry| token_in(&entry, jira)));
    let is_stored = matches!(mine, Ok(Some(_)));
    Ok(match choose(mine, Service::Jira, env)? {
        Some(token) if is_stored => JiraToken::Stored(token),
        Some(token) => JiraToken::Variable(token),
        None if has_entry => JiraToken::Foreign,
        None => JiraToken::Missing,
    })
}

#[cfg(test)]
mod tests;
