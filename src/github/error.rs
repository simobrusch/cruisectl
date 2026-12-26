//! Why GitHub did not do what it was asked for.

use std::fmt;

use jiff::Timestamp;
use reqwest::Url;
use reqwest::header::HeaderMap;
use serde_json::Value;

use crate::http::text::presentable;
use crate::http::web::{Failure, Reply};
use crate::secrets::{Secret, redact};

pub(super) const SSO: &str = "X-GitHub-SSO";
const NEEDED_RIGHTS: &str = "X-Accepted-GitHub-Permissions";
const NEEDED_SCOPES: &str = "X-Accepted-OAuth-Scopes";
/// How GitHub begins when the plan of a repo lacks something. No login can change that.
pub(super) const NOT_IN_PLAN: &str = "Upgrade to GitHub";
const TOO_LATE: &str = "GitHub didn't answer in time. Try again.";
pub(super) const SCOPES: &str = "X-OAuth-Scopes";

/// For a change, only [`Failed::NoAnswer`] leaves open whether it was made. All
/// others are certain: nothing was changed.
///
/// Only [`Failed::Login`] concerns everything. [`Failed::Sso`],
/// [`Failed::MissingRight`] and [`Failed::NotFound`] are about one repo or one
/// action, and the others may go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The request did not reach GitHub.
    Offline,
    /// GitHub gave no answer of its own. The text says why.
    NoAnswer(String),
    /// Something stopped the request before it was sent. The text says what.
    NotSent(String),
    /// GitHub doesn't accept the login, or it belongs to somebody else by now.
    /// Nobody tries it again until the user wants to.
    Login(String),
    /// The organization wants the user to log in through it first. The link is
    /// GitHub's own and good for an hour.
    Sso {
        link: Option<String>,
    },
    /// The login may not do this. `needs` has GitHub's words, and the right if GitHub
    /// names one.
    MissingRight {
        needs: String,
    },
    /// Also for a private repo that the login may not see.
    NotFound,
    /// Nothing may be sent before this time.
    Limit {
        until: Timestamp,
    },
    /// It isn't as it was when the user looked, such as after a push.
    Conflict(String),
    /// A person changed what this would replace, and wants to keep that.
    Theirs(String),
    Refused(String),
    /// The answer makes no sense or is too large.
    Unreadable(String),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => f.write_str("You're offline."),
            Self::Sso { link: Some(link) } => write!(
                f,
                "The organization wants you to log in through it first. Open {link} and try again."
            ),
            Self::Sso { link: None } => f.write_str(
                "The organization wants you to log in through it first. \
                 Allow your login for it on GitHub and try again.",
            ),
            Self::MissingRight { needs } => {
                write!(f, "GitHub doesn't let your login do this: {needs}")
            }
            Self::NotFound => f.write_str("Not found, or your login may not see it."),
            Self::Limit { until } => {
                let until = until.strftime("%H:%M");
                write!(f, "GitHub is busy. Try again after {until} UTC.")
            }
            Self::NoAnswer(text)
            | Self::NotSent(text)
            | Self::Login(text)
            | Self::Conflict(text)
            | Self::Theirs(text)
            | Self::Refused(text)
            | Self::Unreadable(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Failed {}

impl Failed {
    /// The same for something that came before a change, which wasn't sent then.
    pub(super) fn before_change(self) -> Self {
        match self {
            Self::NoAnswer(why) | Self::Unreadable(why) => Self::NotSent(why),
            other => other,
        }
    }
}

pub(super) fn read_failed(failure: Failure) -> Failed {
    let text = match failure {
        Failure::TooLate => TOO_LATE,
        Failure::Lost => "The connection to GitHub broke. Try again.",
        Failure::TooLarge => {
            let text = "GitHub's answer is too large (more than 32 MB).";
            return Failed::Unreadable(text.into());
        }
        // Nothing was sent, so it doesn't matter what it was.
        _ => return write_failed(failure),
    };
    Failed::NoAnswer(text.into())
}

/// Whether a read failed because GitHub took too long for one request.
pub(super) fn is_too_late(error: &Failed) -> bool {
    matches!(error, Failed::NoAnswer(text) if text == TOO_LATE)
}

/// Whoever asked for the change says that it may have been made.
pub(super) fn write_failed(failure: Failure) -> Failed {
    let text = match failure {
        Failure::Offline => return Failed::Offline,
        Failure::TooLate | Failure::Lost | Failure::TooLarge => {
            return Failed::NoAnswer("GitHub's answer got lost.".into());
        }
        Failure::UnknownSite | Failure::NotPublic => {
            "GitHub wasn't found. Check your connection, and the host in your settings."
        }
        Failure::Proxy => {
            "Your proxy couldn't connect to GitHub. \
             Check the proxy in HTTPS_PROXY or ALL_PROXY."
        }
        Failure::Certificate => {
            "The certificate of GitHub isn't trusted. If your company checks \
             its traffic, add its root certificate to this computer."
        }
    };
    Failed::Refused(text.into())
}

pub(super) fn unreadable() -> Failed {
    Failed::Unreadable(
        "GitHub's answer couldn't be read. Something else may have answered, such as a proxy."
            .into(),
    )
}

/// What an answer without success means, if it is neither about the login nor a
/// limit. `host` is where people open GitHub.
pub(super) fn explain(reply: &Reply, host: &str, secrets: &[Secret]) -> Failed {
    let status = reply.status;
    if let Some(sso) = sso(&reply.headers, host, secrets) {
        return sso;
    }
    let words = words_of_github(&reply.body, secrets);
    let or = |ours: &str| words.clone().unwrap_or_else(|| ours.into());
    match status {
        403 if or("").starts_with(NOT_IN_PLAN) => Failed::Refused(or("")),
        403 => {
            // The header names what the address needs, also if the login has that and
            // something else is wrong.
            let right = missing_right(&reply.headers, secrets);
            let needs = match (&words, right) {
                (Some(words), Some(right)) => format!("{words} (needs {right})"),
                (None, Some(right)) => right,
                (_, None) => or("GitHub gives no reason"),
            };
            Failed::MissingRight { needs }
        }
        404 => Failed::NotFound,
        409 => Failed::Conflict(or("It changed on GitHub in the meantime.")),
        410 => Failed::Refused(or(
            "GitHub no longer offers this. Look for a newer version of cruisectl.",
        )),
        300..400 => Failed::Refused(
            "GitHub has this at another address. The repo may have been renamed. \
             Check its name in your settings."
                .into(),
        ),
        500.. => Failed::NoAnswer(format!("GitHub has a problem (error {status}).")),
        _ => Failed::Refused(or(&format!("GitHub refused this (error {status})."))),
    }
}

/// A header as text that is safe to show.
fn header(headers: &HeaderMap, name: &str, secrets: &[Secret]) -> Option<String> {
    let text = String::from_utf8_lossy(headers.get(name)?.as_bytes());
    Some(presentable(&text, secrets)).filter(|text| !text.is_empty())
}

/// Whether the organization wants another login first. A list that only lacks
/// some entries has this header too, with other words.
pub(super) fn sso(headers: &HeaderMap, host: &str, secrets: &[Secret]) -> Option<Failed> {
    let text = headers.get(SSO)?.to_str().ok()?;
    let rest = text.trim().strip_prefix("required")?;
    let link = rest.split_once("url=").map(|(_, link)| link.trim());
    let link = link
        .and_then(|link| page(link, host))
        .filter(|link| redact(link, secrets) == *link);
    Some(Failed::Sso { link })
}

/// The same for a change. Only these answers are surely GitHub's own refusal.
pub(super) fn explain_change(reply: &Reply, host: &str, secrets: &[Secret]) -> Failed {
    let status = reply.status;
    match status {
        300..=407 | 409..=417 | 422 | 423 | 426 | 428 | 429 | 431 | 451 => {
            explain(reply, host, secrets)
        }
        _ => Failed::NoAnswer(format!("GitHub has a problem (error {status}).")),
    }
}

/// The address, if it is a page of GitHub.
fn page(text: &str, host: &str) -> Option<String> {
    let url = Url::parse(text).ok()?;
    let is_plain = url.username().is_empty() && url.password().is_none() && url.port().is_none();
    let is_ours = url.scheme() == "https" && url.domain() == Some(host);
    (is_plain && is_ours).then(|| url.into())
}

/// The right that the login may lack, in words.
fn missing_right(headers: &HeaderMap, secrets: &[Secret]) -> Option<String> {
    let all = |text: &str| {
        let rights = text.split(',').map(|right| right.trim().replace('_', " "));
        let rights: Vec<_> = rights.map(|right| right.replace('=', ": ")).collect();
        rights.join(" and ")
    };
    if let Some(needed) = header(headers, NEEDED_RIGHTS, secrets) {
        return Some(needed.split(';').map(all).collect::<Vec<_>>().join(", or "));
    }
    let needed = header(headers, NEEDED_SCOPES, secrets)?;
    let has = header(headers, SCOPES, secrets).unwrap_or_default();
    let needed: Vec<_> = needed.split(',').map(str::trim).collect();
    // One of them is enough. With it, the person may not do this.
    let has_one = has.split(',').any(|scope| needed.contains(&scope.trim()));
    (!has_one).then(|| format!("the scope {}", needed.join(" or ")))
}

/// GitHub's own message, and what it says about single fields.
pub(super) fn words_of_github(body: &[u8], secrets: &[Secret]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    // What becomes of a merge has it one level deeper.
    let message = body["message"]
        .as_str()
        .or(body["details"]["message"].as_str());
    let message = message.unwrap_or_default();
    let errors = body["errors"].as_array().into_iter().flatten();
    let errors: Vec<_> = errors.filter_map(about_field).collect();
    let text = match (message, errors.join("; ")) {
        ("", errors) => errors,
        (message, errors) if errors.is_empty() => message.into(),
        (message, errors) => format!("{message}: {errors}"),
    };
    let text = presentable(&text, secrets);
    (!text.is_empty()).then_some(text)
}

fn about_field(error: &Value) -> Option<String> {
    let text = |name: &str| error[name].as_str();
    if let Some(message) = error.as_str().or_else(|| text("message")) {
        return Some(message.into());
    }
    let code = text("code")?;
    let of = text("field").or_else(|| text("resource"));
    Some(of.map_or_else(|| code.into(), |of| format!("{of}: {code}")))
}
