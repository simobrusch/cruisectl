//! Whose login the agents use.
//!
//! What the user logged in with is kept where no agent can write. A login that comes
//! back from a step has to belong to the same account, and only the service itself
//! can tell, see [`super::owner`].

use serde_json::{Value, json};

use super::home::{Folders, HomeError, LOGIN};
use super::leak;
use super::plain::{self, is_file_with_text};

/// Where a file says whose login it is.
const PART: &str = "oauthAccount";

/// It has no `Debug`, so that it doesn't get into a log.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Account {
    id: String,
    organization: Option<String>,
}

impl Account {
    /// `None` without a name for the account.
    pub fn new(id: &Value, organization: &Value) -> Option<Self> {
        Some(Self {
            id: text(id)?,
            organization: text(organization),
        })
    }

    /// Whether this is the account of the user, as far as that is known.
    pub fn is_same_as(&self, users: &Self) -> bool {
        let is_known = users.organization.is_some();
        self.id == users.id && (!is_known || self.organization == users.organization)
    }
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| !text.is_empty());
    text.map(Into::into)
}

/// `None` if it doesn't say so.
fn read(file: &[u8]) -> Option<Account> {
    let file: Value = serde_json::from_slice(file).ok()?;
    let account = &file[PART];
    Account::new(&account["accountUuid"], &account["organizationUuid"])
}

/// Whether this file says whose login it is.
pub(super) fn is_named(file: &[u8]) -> bool {
    read(file).is_some()
}

/// Only what this file says about the account. The program also keeps keys and
/// settings in it.
pub(super) fn only_account(file: &[u8]) -> Option<String> {
    let file: Value = serde_json::from_slice(file).ok()?;
    Some(json!({ PART: file[PART] }).to_string())
}

/// The account that the user logged in with, if the login that counts is still there
/// and doesn't name another organization.
pub(super) fn check(folders: &Folders) -> Result<Account, HomeError> {
    let login = folders.login.join(LOGIN);
    if !is_file_with_text(&login) {
        return Err(HomeError::NoLogin);
    }
    let known = plain::read(&folders.account).ok();
    let known = known.and_then(|file| read(&file));
    let known = known.ok_or(HomeError::OtherAccount)?;
    if leak::is_too_large(folders) {
        return Err(HomeError::OtherAccount);
    }
    let login = plain::read(&login).ok();
    let login = login.and_then(|file| serde_json::from_slice::<Value>(&file).ok());
    let named = login.and_then(|login| text(&login["organizationUuid"]));
    let is_other = |ours: &String| named.is_some_and(|named| named != *ours);
    if known.organization.as_ref().is_some_and(is_other) {
        return Err(HomeError::OtherAccount);
    }
    Ok(known)
}
