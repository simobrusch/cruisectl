//! The token for GitHub that the user made, which belongs to one host.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{Secret, SecretError, choose};
use crate::cli::Service;

/// What there is for a host.
#[derive(Debug)]
pub enum GitHubToken {
    Found(Secret),
    /// The keyring only has one for another host.
    Foreign,
    Missing,
}

/// What the keyring keeps. Without the host, a token could go to whatever host the
/// settings name later.
#[derive(Deserialize, Serialize)]
struct Entry<'a> {
    #[serde(borrow)]
    host: Cow<'a, str>,
    #[serde(borrow)]
    token: Cow<'a, str>,
}

pub(crate) fn entry(host: &str, token: &Secret) -> Secret {
    let entry = Entry {
        host: host.into(),
        token: token.expose().into(),
    };
    let text = written(&entry);
    Secret::new(str::from_utf8(&text).expect("JSON is UTF-8"))
}

fn room(entry: &Entry) -> usize {
    super::room(entry.host.len() + entry.token.len())
}

fn written(entry: &Entry) -> Zeroizing<Vec<u8>> {
    super::written(entry, room(entry))
}

/// `None` if it is for another host, or in a form of which nobody knows the host.
fn token_in(entry: &Secret, host: &str) -> Option<Secret> {
    let entry: Entry = serde_json::from_str(entry.expose()).ok()?;
    let is_mine = entry.host.eq_ignore_ascii_case(host);
    is_mine.then(|| Secret::new(&entry.token))
}

/// The token for this host: the one from the keyring, then the one in the
/// environment. The variable names no host, so whoever sets it says what it's for.
pub fn token_for(
    host: &str,
    stored: Result<Option<Secret>, SecretError>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<GitHubToken, SecretError> {
    let has_entry = matches!(stored, Ok(Some(_)));
    let mine = stored.map(|entry| entry.and_then(|entry| token_in(&entry, host)));
    Ok(match choose(mine, Service::Github, env)? {
        Some(token) => GitHubToken::Found(token),
        None if has_entry => GitHubToken::Foreign,
        None => GitHubToken::Missing,
    })
}

#[cfg(test)]
mod tests;
