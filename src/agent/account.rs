//! Whose login the agents use.
//!
//! All agents can change the login that they share, so one of them could put
//! that of a stranger there, who would then get everything that the others send.
//! What the user logged in with is kept where no agent can write.
//!
//! The login itself doesn't always say whose it is. So this doesn't notice who
//! replaces only that, and leaves the name of the account beside it alone.

use std::path::Path;

use serde_json::Value;

use super::home::{ACCOUNT, Folders, HomeError, LOGIN};
use super::leak;
use super::plain::{self, is_file_with_text};

#[derive(PartialEq, Eq)]
struct Account {
    id: String,
    organization: Option<String>,
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| !text.is_empty());
    text.map(Into::into)
}

/// `None` if it doesn't say so.
fn read(file: &[u8]) -> Option<Account> {
    let file: Value = serde_json::from_slice(file).ok()?;
    let account = &file["oauthAccount"];
    Some(Account {
        id: text(&account["accountUuid"])?,
        organization: text(&account["organizationUuid"]),
    })
}

/// Whether this file says whose login it is.
pub(super) fn is_named(file: &[u8]) -> bool {
    read(file).is_some()
}

/// Whether the login is still the one of the user.
pub(super) fn check(folders: &Folders) -> Result<(), HomeError> {
    let login = folders.login.join(LOGIN);
    if !is_file_with_text(&login) {
        return Err(HomeError::NoLogin);
    }
    let account = |path: &Path| plain::read(path).ok().and_then(|file| read(&file));
    let now = account(&folders.login.join(ACCOUNT));
    let known = account(&folders.account).filter(|known| Some(known) == now.as_ref());
    let known = known.ok_or(HomeError::OtherAccount)?;
    // Only an agent puts that much there.
    if leak::is_too_large(folders) {
        return Err(HomeError::OtherAccount);
    }
    let login = plain::read(&login).ok();
    let login = login.and_then(|file| serde_json::from_slice::<Value>(&file).ok());
    let named = login.and_then(|login| text(&login["organizationUuid"]));
    let is_other = |ours: String| named.is_some_and(|named| named != ours);
    if known.organization.is_some_and(is_other) {
        return Err(HomeError::OtherAccount);
    }
    Ok(())
}
