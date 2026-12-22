//! Tokens: kept in the keyring or the environment, and never shown.

use std::fmt;

use crate::cli::Service;

const KEYRING_NAME: &str = "cruisectl";

/// A token. It cannot be printed or saved by accident.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(token: &str) -> Self {
        Self(token.to_string())
    }

    /// The token itself, only for handing it to the service it belongs to.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// The keyring is missing, locked or failing. The cause is left out, since
/// keyring errors can carry stored data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Could not reach your keyring. Start or unlock your keyring and try again.")]
pub struct SecretError;

pub trait SecretStore {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError>;
    fn set(&self, service: Service, secret: &Secret) -> Result<(), SecretError>;
    /// Returns whether there was a token to delete.
    fn delete(&self, service: Service) -> Result<bool, SecretError>;
}

/// The system keyring, with separate entries for each profile.
pub struct Keyring {
    profile: String,
}

impl Keyring {
    pub fn new(profile: &str) -> Self {
        Self {
            profile: profile.to_string(),
        }
    }

    fn entry(&self, service: Service) -> Result<keyring::Entry, SecretError> {
        let kind = match service {
            Service::Jira => "jira",
            Service::Github => "github",
        };
        let user = format!("{}/{kind}", self.profile);
        keyring::Entry::new(KEYRING_NAME, &user).map_err(|_| SecretError)
    }
}

impl SecretStore for Keyring {
    fn get(&self, service: Service) -> Result<Option<Secret>, SecretError> {
        match self.entry(service)?.get_password() {
            Ok(token) => Ok(Some(Secret(token))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(SecretError),
        }
    }

    fn set(&self, service: Service, secret: &Secret) -> Result<(), SecretError> {
        let entry = self.entry(service)?;
        entry.set_password(secret.expose()).map_err(|_| SecretError)
    }

    fn delete(&self, service: Service) -> Result<bool, SecretError> {
        match self.entry(service)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(_) => Err(SecretError),
        }
    }
}

/// The variable that is used when the keyring has no token.
pub fn variable(service: Service) -> &'static str {
    match service {
        Service::Jira => "CRUISECTL_JIRA_TOKEN",
        Service::Github => "CRUISECTL_GITHUB_TOKEN",
    }
}

/// The token in the environment, without the spaces and line ends around it.
/// A blank variable counts as not set.
pub fn from_env(service: Service, env: &dyn Fn(&str) -> Option<String>) -> Option<Secret> {
    let value = env(variable(service))?;
    let token = value.trim();
    (!token.is_empty()).then(|| Secret::new(token))
}

/// Finds a token: in the keyring first, then in the environment.
pub fn lookup(
    store: &dyn SecretStore,
    service: Service,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Secret>, SecretError> {
    let stored = store.get(service);
    if let Ok(Some(secret)) = stored {
        return Ok(Some(secret));
    }
    match from_env(service, env) {
        Some(secret) => Ok(Some(secret)),
        None => stored,
    }
}

/// Replaces every occurrence of every secret with `***`.
pub fn redact(text: &str, secrets: &[Secret]) -> String {
    // Marking bytes first also covers secrets that overlap each other.
    let mut hidden = vec![false; text.len()];
    for secret in secrets.iter().filter(|secret| !secret.0.is_empty()) {
        for (start, _) in text.char_indices() {
            if text[start..].starts_with(&secret.0) {
                hidden[start..start + secret.0.len()].fill(true);
            }
        }
    }
    let mut clean = String::with_capacity(text.len());
    let mut inside = false;
    for (start, character) in text.char_indices() {
        if !hidden[start] {
            clean.push(character);
        } else if !inside {
            clean.push_str("***");
        }
        inside = hidden[start];
    }
    clean
}

#[cfg(test)]
pub(crate) mod tests;
