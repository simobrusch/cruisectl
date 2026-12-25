//! Logs. GitHub only names their address, which is on a host of someone else.

use std::ops::Range;

use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, HeaderMap, HeaderValue, LOCATION, RANGE};
use reqwest::{Request, Url};

use super::error::{Failed, read_failed, unreadable};
use super::line::get;
use crate::http::web::{Failure, Reply};

/// Names that only mean something at home or in a company.
const LOCAL: [&str; 6] = [
    "localhost",
    "local",
    "localdomain",
    "internal",
    "lan",
    "home.arpa",
];

/// A log or a part of it, as raw bytes: see [`super::log_lines`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPart {
    pub bytes: Vec<u8>,
    /// Of the whole log.
    pub size: u64,
    /// Whether this is all of it, also if only a part was asked for: some hosts don't
    /// know parts.
    pub is_whole: bool,
}

/// Where the log is, if GitHub named a place that may be asked.
pub(super) fn place(reply: &Reply, scheme: &str, api: &str) -> Result<Url, Failed> {
    let there = reply.headers.get(LOCATION);
    let there = there.and_then(|there| address(there.to_str().ok()?, scheme, api));
    there.ok_or_else(|| {
        let text = "GitHub named an address for the log that isn't safe, so it wasn't read.";
        Failed::Unreadable(text.into())
    })
}

/// The address, if it has this scheme and names a public host other than `api`. A
/// number could be a computer in the user's own network.
pub(super) fn address(text: &str, scheme: &str, api: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let host = url.domain()?.trim_end_matches('.').to_lowercase();
    let is_below = |end: &str| {
        let rest = host.strip_suffix(end);
        rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    let is_public = host.contains('.') && !LOCAL.into_iter().any(is_below);
    let is_plain = url.username().is_empty() && url.password().is_none() && url.port().is_none();
    (url.scheme() == scheme && is_public && is_plain && host != api).then_some(url)
}

/// The request for a log. It must be sent without a login.
pub(super) fn request(place: &Url, range: Option<&Range<u64>>) -> Request {
    let mut request = get(place);
    if let Some(range) = range {
        let last = range.end.saturating_sub(1).max(range.start);
        let range = format!("bytes={}-{last}", range.start);
        let range = HeaderValue::from_str(&range).expect("only digits");
        let headers = request.headers_mut();
        headers.insert(RANGE, range);
        // The numbers count for the bytes as they are sent.
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    }
    request
}

pub(super) fn failed(failure: Failure) -> Failed {
    match failure {
        Failure::NotPublic => Failed::Unreadable(
            "The log is at an address in a private network, so it wasn't read. \
             Open it on GitHub instead."
                .into(),
        ),
        other => read_failed(other),
    }
}

pub(super) fn part(reply: Reply, range: Option<Range<u64>>) -> Result<LogPart, Failed> {
    match (reply.status, range) {
        (200, _) => Ok(LogPart {
            size: reply.body.len() as u64,
            bytes: reply.body,
            is_whole: true,
        }),
        (206, Some(range)) => {
            let (first, size) = range_of(&reply.headers).ok_or_else(unreadable)?;
            let first = first.ok_or_else(unreadable)?;
            let count = reply.body.len() as u64;
            let wanted = range.end.min(size).saturating_sub(range.start);
            if count == 0 {
                return Err(unreadable());
            }
            if first != (range.start, range.start + count - 1) || count > wanted.max(1) {
                return Err(unreadable());
            }
            Ok(LogPart {
                bytes: reply.body,
                size,
                is_whole: count == size,
            })
        }
        // The part begins after the end.
        (416, Some(_)) => {
            let (_, size) = range_of(&reply.headers).ok_or_else(unreadable)?;
            Ok(LogPart {
                bytes: Vec::new(),
                size,
                is_whole: size == 0,
            })
        }
        // The step still runs, or the log is too old.
        (404 | 410, _) => Err(Failed::NotFound),
        (status, _) => {
            let text = format!("The log couldn't be read (error {status}). Try again.");
            Err(Failed::NoAnswer(text))
        }
    }
}

/// The first and the last byte of a part, and the size of the whole, from
/// `bytes 0-1999/12345` or `bytes */12345`.
fn range_of(headers: &HeaderMap) -> Option<(Option<(u64, u64)>, u64)> {
    let text = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (range, size) = text.trim().strip_prefix("bytes ")?.split_once('/')?;
    let size = size.parse().ok()?;
    if range == "*" {
        return Some((None, size));
    }
    let (first, last) = range.split_once('-')?;
    Some((Some((first.parse().ok()?, last.parse().ok()?)), size))
}
