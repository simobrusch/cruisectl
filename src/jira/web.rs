//! Sends requests, and decides where they may go.

use std::error::Error;
use std::time::Duration;

use reqwest::header::HeaderMap;
use reqwest::{ClientBuilder, Request, Url, redirect, retry};

use super::error::Failure;
use super::names::{self, Lookup, Names};
use crate::config::cloud_site;
use crate::ports::PortError;

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
/// For one request, from connecting to the last byte of the answer.
const REQUEST_LIMIT: Duration = Duration::from_secs(20);
const LARGEST_ANSWER: usize = 32 * 1024 * 1024;
/// Where Atlassian takes tokens with scopes.
const API_HOST: &str = "api.atlassian.com";

#[derive(Clone)]
pub(crate) struct Web {
    http: reqwest::Client,
    scheme: &'static str,
}

pub(super) struct Reply {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

impl Web {
    pub fn new() -> Result<Self, PortError> {
        // With rustls, only missing root certificates can make this fail.
        let http = only_https(names::system).build().map_err(|_| {
            PortError::Refused(
                "Could not find the root certificates of this computer. \
                 Install the package ca-certificates and try again."
                    .into(),
            )
        })?;
        Ok(Self {
            http,
            scheme: "https",
        })
    }

    /// The real client, but with names and a proxy from the test.
    #[cfg(test)]
    pub fn real(names: Lookup, proxy: Option<reqwest::Proxy>) -> Self {
        let http = only_https(names).no_proxy();
        let http = proxy.into_iter().fold(http, ClientBuilder::proxy);
        Self {
            http: http.build().expect("should build"),
            scheme: "https",
        }
    }

    /// Sends everything to the fake server, whatever the host is.
    #[cfg(test)]
    pub fn to_fake(fake: &super::fake::Fake) -> Self {
        let http = limited(names::system).unix_socket(fake.socket()).build();
        Self {
            http: http.expect("should build"),
            scheme: "http",
        }
    }

    /// The address of a site in Jira Cloud, which has to be a bare host name.
    pub fn site(&self, site: &str) -> Result<Url, PortError> {
        let site = cloud_site(site);
        let url = site.and_then(|site| Url::parse(&format!("{}://{site}", self.scheme)).ok());
        url.ok_or_else(|| {
            PortError::Refused(
                "The Jira site in your settings isn't valid. \
                 Write an address of Jira Cloud, like example.atlassian.net."
                    .into(),
            )
        })
    }

    /// The address for tokens with scopes. The ID comes from outside.
    pub fn cloud(&self, id: &str) -> Option<Url> {
        let is_id = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let url = format!("{}://{API_HOST}/ex/jira/{id}", self.scheme);
        is_id.then(|| Url::parse(&url).ok()).flatten()
    }

    pub(super) async fn send(&self, request: Request) -> Result<Reply, Failure> {
        let mut response = self.http.execute(request).await.map_err(|e| why(&e))?;
        let mut body = Vec::new();
        let announced = response.content_length().unwrap_or(0);
        if announced > LARGEST_ANSWER as u64 {
            return Err(Failure::TooLarge);
        }
        while let Some(chunk) = response.chunk().await.map_err(|e| why(&e))? {
            if body.len() + chunk.len() > LARGEST_ANSWER {
                return Err(Failure::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Reply {
            status: response.status().as_u16(),
            headers: std::mem::take(response.headers_mut()),
            body,
        })
    }
}

/// The address of `path` below `base`. Story keys and IDs in it come from Jira,
/// so it must not be able to leave `base`.
pub(super) fn address(base: &Url, path: &str, query: &[(&str, &str)]) -> Result<Url, PortError> {
    let segments = path.strip_prefix('/').map(|path| path.split('/'));
    let segments = segments.filter(|segments| segments.clone().all(is_plain));
    let mut url = base.clone();
    let (Some(segments), Ok(mut path)) = (segments, url.path_segments_mut()) else {
        return Err(PortError::Refused(
            "cruisectl built a wrong address for Jira, so nothing was sent. Please report this."
                .into(),
        ));
    };
    path.pop_if_empty().extend(segments);
    drop(path);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

/// Whether this part of a path stays where it is. Parsers of addresses treat
/// `\` like `/`, and leave out tabs and line ends, so `.\t.` is `..` for them.
fn is_plain(segment: &str) -> bool {
    let dots = segment.to_lowercase().replace("%2e", ".");
    let is_harmless = |c: char| c != '\\' && !c.is_control();
    !["", ".", ".."].contains(&dots.as_str()) && segment.chars().all(is_harmless)
}

fn only_https(lookup: Lookup) -> ClientBuilder {
    limited(lookup).https_only(true)
}

fn limited(lookup: Lookup) -> ClientBuilder {
    reqwest::Client::builder()
        .user_agent(concat!("cruisectl/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_LIMIT)
        .timeout(REQUEST_LIMIT)
        .dns_resolver(Names(lookup))
        // A redirect could lead the login to another host.
        .redirect(redirect::Policy::none())
        // Only we know what may be sent twice.
        .retry(retry::never())
}

fn why(error: &reqwest::Error) -> Failure {
    if let Some(failure) = from_words(&causes(error)) {
        failure
    } else if error.is_connect() {
        Failure::Offline
    } else if error.is_timeout() {
        Failure::TooLate
    } else {
        Failure::Lost
    }
}

/// These errors have no public types, so only their words tell them apart. If
/// the words ever change, the user reads "You're offline." instead.
pub(super) fn from_words(causes: &str) -> Option<Failure> {
    let mentions = |words: &str| causes.contains(words);
    if mentions("invalid peer certificate") {
        Some(Failure::Certificate)
    } else if mentions("tunnel error") || mentions("error connecting to socks proxy") {
        // Without a network, the proxy can't be reached either.
        let is_reached = !mentions("failed to create underlying connection");
        is_reached.then_some(Failure::Proxy)
    } else if mentions("dns error") || mentions("error resolving for socks proxy") {
        is_unknown_name(causes).then_some(Failure::UnknownSite)
    } else {
        None
    }
}

/// The words of glibc, for a name without a host and for one without an
/// address, and those of musl. Without a network it says something else.
fn is_unknown_name(causes: &str) -> bool {
    [
        "Name or service not known",
        "No address associated",
        "Name does not resolve",
    ]
    .iter()
    .any(|text| causes.contains(text))
}

pub(super) fn causes(error: &(dyn Error + 'static)) -> String {
    let mut causes = error.to_string();
    let mut next = error.source();
    while let Some(cause) = next {
        causes = format!("{causes}\n{cause}");
        next = cause.source();
    }
    causes
}
