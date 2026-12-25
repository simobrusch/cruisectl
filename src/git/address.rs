//! The address that a push goes to.

use std::fmt;

use super::error::GitError;

/// What Git gets from us. `ext::` and other helpers would run a program.
const SCHEMES: [&str; 6] = ["https", "http", "ssh", "git+ssh", "ssh+git", "file"];
/// How the tokens of GitHub and GitLab begin.
const TOKENS: [&str; 7] = [
    "github_pat_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "glpat-",
];

/// The address of a remote as it was when the user linked the repo.
#[derive(Clone, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    /// Takes `https://`, `ssh://`, `host:path` and whole paths of folders.
    pub fn parse(text: &str) -> Result<Self, GitError> {
        let refuse = |why| Err(GitError::Address(why));
        if text.is_empty() || text.starts_with('-') || text.chars().any(char::is_control) {
            return refuse("it is empty or has characters that don't belong there");
        }
        if text.starts_with('/') {
            return Ok(Self(text.to_string()));
        }
        if let Some((scheme, rest)) = text.split_once("://")
            && !scheme.contains([':', '/'])
        {
            if !SCHEMES.contains(&scheme) {
                return refuse("only https, http, ssh and folders are supported");
            }
            if rest.starts_with('-') {
                return refuse("the name of the host starts with a hyphen");
            }
            if has_password(scheme, rest) {
                return Err(GitError::Password);
            }
            return Ok(Self(text.to_string()));
        }
        match text.split_once(':') {
            Some((host, path)) if !host.is_empty() && !host.contains('/') => {
                if path.starts_with(':') {
                    return refuse("it would start a helper program");
                }
                Ok(Self(text.to_string()))
            }
            _ => refuse("a folder has to be given with its whole path"),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is an address of a repo with this name, such as `shop/pay`, on
    /// whatever host.
    pub fn is_of(&self, repo: &str) -> bool {
        let path = self.0.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let start = path.len().checked_sub(repo.len());
        let split = start.and_then(|start| path.split_at_checked(start));
        // Whatever comes before has to end where the name of a folder begins.
        split.is_some_and(|(before, name)| {
            name.eq_ignore_ascii_case(repo) && before.ends_with(['/', ':'])
        })
    }

    /// For the settings of a work folder, where an agent can read it. The name
    /// in an SSH address stays, since nothing works without it.
    pub(super) fn without_login(&self) -> String {
        if self.0.starts_with("http") {
            return without_logins(&self.0);
        }
        self.0.clone()
    }
}

/// A name alone is no secret, but many services take a token in its place.
fn has_password(scheme: &str, rest: &str) -> bool {
    let host = rest.split('/').next().unwrap_or_default();
    let Some((login, _)) = host.rsplit_once('@') else {
        return false;
    };
    let is_token = TOKENS.iter().any(|start| login.starts_with(start));
    login.contains(':') || (scheme.starts_with("http") && is_token)
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&without_logins(&self.0))
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Address({self})")
    }
}

/// Removes `user:password@` from every address in a text.
pub(super) fn without_logins(text: &str) -> String {
    let mut parts = text.split("://");
    let mut clean = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(['/', ' ', '\'', '"', '\n']).unwrap_or(part.len());
        let start = part[..end].rfind('@').map_or(0, |at| at + 1);
        clean.push_str("://");
        clean.push_str(&part[start..]);
    }
    clean
}
