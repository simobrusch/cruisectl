//! Turns what went wrong into plain words.

use reqwest::Method;
use reqwest::header::HeaderMap;
use serde_json::Value;

use super::login::MYSELF;
use super::web::Reply;
use crate::clean::clean;
use crate::ports::{LoginProblem, PortError};
use crate::secrets::{Secret, redact, redact_cut};

const LONGEST_TEXT: usize = 300;
/// In bytes. An answer can be much larger than what anyone wants to read.
const MOST_READ: usize = 64 * 1024;
/// Why Jira did not accept a login. It can come with any status.
const LOGIN_REASON: &str = "X-Seraph-LoginReason";

/// Why there is no usable answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Offline,
    UnknownSite,
    Proxy,
    Certificate,
    TooLate,
    Lost,
    TooLarge,
}

impl Failure {
    pub fn of_read(self) -> PortError {
        let text = match self {
            Self::TooLate => "Jira didn't answer in time. Try again.",
            Self::Lost => "The connection to Jira broke. Try again.",
            Self::TooLarge => {
                let text = "Jira's answer is too large (more than 32 MB).";
                return PortError::Other(text.into());
            }
            // Nothing was sent, so it doesn't matter what it was.
            _ => return self.of_write(),
        };
        PortError::NoAnswer(text.into())
    }

    /// Whoever asked for the change says that it may have been made.
    pub fn of_write(self) -> PortError {
        let text = match self {
            Self::Offline => return PortError::Offline,
            Self::TooLate | Self::Lost | Self::TooLarge => {
                return PortError::NoAnswer("Jira's answer got lost.".into());
            }
            Self::UnknownSite => {
                "Your Jira site wasn't found. Check its name in your settings, \
                 and your connection."
            }
            Self::Proxy => {
                // With `socks5h`, a wrong name of the site ends here too.
                "Your proxy couldn't connect to Jira. Check the name of your Jira site in your \
                 settings, and the proxy in HTTPS_PROXY or ALL_PROXY."
            }
            Self::Certificate => {
                "The certificate of the Jira site isn't trusted. If your company checks \
                 its traffic, add its root certificate to this computer."
            }
        };
        PortError::Refused(text.into())
    }
}

/// What an answer without success means.
pub(super) fn explain(method: &Method, path: &str, reply: &Reply, secrets: &[Secret]) -> PortError {
    if let Some(problem) = login_problem(reply) {
        return PortError::Login(problem);
    }
    let is_read = method == Method::GET;
    // On these addresses, reading takes no other permission than a license.
    let needs_license = path.starts_with("/rest/agile/") || path.starts_with("/rest/software/");
    let status = reply.status;
    let ours = match status {
        500.. => {
            let advice = if is_read { " Try again later." } else { "" };
            let text = format!("Jira has a problem (error {status}).{advice}");
            return PortError::NoAnswer(text);
        }
        300..400 => {
            let text = "Jira moved to another address. Check the site in your settings.";
            return PortError::Refused(text.into());
        }
        410 => {
            let text = "Jira no longer offers this. Look for a newer version of cruisectl.";
            return PortError::Refused(text.into());
        }
        // Every account may read itself, so this can't be a matter of permission.
        404 if path == MYSELF => {
            let text = "There is no Jira at this address. Check the site in your settings.";
            return PortError::Refused(text.into());
        }
        403 if is_read && needs_license => return PortError::Login(LoginProblem::NoLicense),
        403 => "You don't have permission for this in Jira. Ask an administrator.".into(),
        404 => "Jira can't find this. It may be deleted, or you may not see it.".into(),
        413 => "This is too large for Jira.".into(),
        _ => format!("Jira refused this (error {status})."),
    };
    PortError::Refused(words_of_jira(&reply.body, secrets).unwrap_or(ours))
}

/// Whether the login is the problem, which an answer can also hide: without a
/// valid one, Jira may answer as if nobody was logged in.
pub(super) fn login_problem(reply: &Reply) -> Option<LoginProblem> {
    let is_denied = matches!(reply.status, 401 | 403);
    if has_reason(&reply.headers, "AUTHENTICATION_DENIED") {
        Some(LoginProblem::Blocked)
    } else if is_denied && says(&reply.body, "scope does not match") {
        Some(LoginProblem::MissingScope)
    } else if reply.status == 401 || has_reason(&reply.headers, "AUTHENTICATED_FAILED") {
        Some(LoginProblem::Rejected)
    } else {
        None
    }
}

fn has_reason(headers: &HeaderMap, reason: &str) -> bool {
    let mut reasons = headers.get_all(LOGIN_REASON).iter();
    reasons.any(|value| says(value.as_bytes(), reason))
}

fn says(text: &[u8], part: &str) -> bool {
    String::from_utf8_lossy(text).contains(part)
}

/// Jira's own messages: the general ones, then those about single fields.
fn words_of_jira(body: &[u8], secrets: &[Secret]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let general = body["errorMessages"].as_array().into_iter().flatten();
    let general = general.filter_map(Value::as_str).map(String::from);
    let fields = body["errors"].as_object().into_iter().flatten();
    let fields = fields.filter_map(|(name, text)| Some(format!("{name}: {}", text.as_str()?)));
    let text = general.chain(fields).collect::<Vec<_>>().join(" ");
    let text = presentable(&text, secrets);
    (!text.is_empty()).then_some(text)
}

/// Text from outside, safe to show. It's cleaned first, since that can put a
/// token together, and shortened last, as half a token is harder to recognize.
/// Only a very long text loses its end before that, to save work.
pub(super) fn presentable(text: &str, secrets: &[Secret]) -> String {
    let start = start_of(text, MOST_READ);
    let redact = if start.len() < text.len() {
        redact_cut
    } else {
        redact
    };
    let text = redact(clean(start).trim(), secrets);
    if text.chars().count() <= LONGEST_TEXT {
        return text;
    }
    text.chars().take(LONGEST_TEXT - 1).chain(['…']).collect()
}

/// At most this many bytes, but only whole characters.
fn start_of(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
