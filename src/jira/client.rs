//! Asks Jira and changes things there, with the login of one account.

use std::collections::HashSet;
use std::panic::resume_unwind;
use std::sync::{Mutex, PoisonError};

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::{Method, Request, Url};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::SemaphorePermit;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use super::error::{Failure, explain, login_problem, presentable};
use super::limit::Limit;
use super::login::{basic, secret_forms};
use super::wait::{self, Next, Turns};
use super::web::{Reply, Web, address};
use crate::ports::PortError;
use crate::secrets::Secret;

/// The limits of Jira count for a whole company, so one person takes little.
const MOST_AT_ONCE: usize = 4;
/// In bytes. The engine has one thread, which larger answers would hold up.
const LARGE: usize = 1024 * 1024;
const JSON: HeaderValue = HeaderValue::from_static("application/json");

pub struct Client {
    web: Web,
    base: Url,
    login: HeaderValue,
    secrets: Vec<Secret>,
    turns: Turns,
    /// Outdated addresses that the log already has.
    outdated: Mutex<HashSet<String>>,
}

/// What Jira said to a change that it made, at least in part.
#[derive(Debug)]
pub struct Answer {
    /// 207 means that some of several stories may have failed.
    pub status: u16,
    pub body: Option<Value>,
}

/// A change that failed, with the status of the answer if there was one.
#[derive(Clone, Debug)]
pub(super) struct NotDone {
    pub status: Option<u16>,
    pub error: PortError,
}

impl From<PortError> for NotDone {
    fn from(error: PortError) -> Self {
        Self {
            status: None,
            error,
        }
    }
}

/// A question that Jira only takes by POST. It's asked again like any other
/// read, so all of them are named here: none may change anything.
pub(super) struct Question(&'static str);

impl Question {
    pub const STORIES: Self = Self("/rest/api/3/issue/bulkfetch");
}

/// A failed read, with the status of the answer if there was one.
#[derive(Clone, Debug)]
pub(super) struct NotRead {
    pub status: Option<u16>,
    pub error: PortError,
}

impl NotRead {
    /// Whether nobody answered. An error of Jira's is an answer too.
    pub fn is_silence(&self) -> bool {
        self.status.is_none() && matches!(self.error, PortError::NoAnswer(_))
    }
}

impl From<PortError> for NotRead {
    fn from(error: PortError) -> Self {
        Self {
            status: None,
            error,
        }
    }
}

impl From<NotRead> for PortError {
    fn from(failure: NotRead) -> Self {
        failure.error
    }
}

impl Client {
    /// `base` must come from [`Web`], which decides where a login may go.
    pub(super) fn new(web: Web, base: Url, email: &str, token: &Secret) -> Self {
        Self {
            web,
            base,
            login: basic(email, token),
            secrets: secret_forms(email, token),
            turns: Turns::new(MOST_AT_ONCE),
            outdated: Mutex::default(),
        }
    }

    /// Reads something. While Jira is busy, this waits and asks again.
    pub async fn get<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, PortError> {
        Ok(self.read(path, query).await?)
    }

    /// Like [`Client::get`], for callers that need the status of a failure.
    pub(super) async fn read<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, NotRead> {
        let url = address(&self.base, path, query)?;
        self.ask(path, || Request::new(Method::GET, url.clone()), Ok)
            .await
    }

    /// Like [`Client::read`], and turns the answer into something else.
    pub(super) async fn read_as<T: Send + 'static>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        turn: impl FnOnce(Value) -> Result<T, PortError> + Send + 'static,
    ) -> Result<T, NotRead> {
        let url = address(&self.base, path, query)?;
        let request = || Request::new(Method::GET, url.clone());
        self.ask(path, request, turn).await
    }

    /// Like [`Client::read`], for a question that is too long for an address.
    pub(super) async fn read_by_post<T: DeserializeOwned + Send + 'static>(
        &self,
        Question(path): Question,
        body: &Value,
    ) -> Result<T, NotRead> {
        let url = address(&self.base, path, &[])?;
        self.ask(path, || with_body(Method::POST, url.clone(), body), Ok)
            .await
    }

    async fn ask<A: DeserializeOwned, T: Send + 'static>(
        &self,
        path: &str,
        request: impl Fn() -> Request + Send + Sync,
        turn: impl FnOnce(A) -> Result<T, PortError> + Send + 'static,
    ) -> Result<T, NotRead> {
        let mut tries = 0;
        let reply = loop {
            let turn = self.turns.next().await?;
            let reply = self.exchange(turn, request(), path, Failure::of_read);
            let reply = reply.await?;
            if !matches!(reply.status, 429 | 503) {
                break reply;
            }
            tries += 1;
            let asked = wait::asked(&reply.headers);
            let next = wait::next(tries, asked);
            let (Next::TryAfter(pause) | Next::GiveUpFor(pause)) = next;
            // The others add an extra of their own.
            self.turns.pause(&reply, asked.unwrap_or(pause));
            if next == Next::GiveUpFor(pause) {
                return Err(wait::busy_for(pause).into());
            }
            sleep(pause).await;
        };
        if !reply.is_success() || login_problem(&reply).is_some() {
            return Err(NotRead {
                status: Some(reply.status),
                error: explain(&Method::GET, path, &reply, &self.secrets),
            });
        }
        let path = shape(path);
        let is_large = reply.body.len() > LARGE;
        let work = move || turn(parse(&path, &reply.body)?);
        Ok(if is_large { aside(work).await } else { work() }?)
    }

    /// Changes something. It's sent once: Jira can't tell a repeated change
    /// from a second one. If it's unknown whether the change was made, the
    /// error is [`PortError::NoAnswer`].
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        body: &Value,
    ) -> Result<Answer, PortError> {
        let limit = Limit::start();
        let turn = self.turn(limit).await?;
        let sent = self.change(turn, method, path, body, limit).await;
        sent.map_err(|failure| failure.error)
    }

    /// Waits until a change may be sent. If that is too late, it's an error.
    pub(super) async fn turn(&self, limit: Limit) -> Result<SemaphorePermit<'_>, PortError> {
        limit.prepare(self.turns.next()).await
    }

    /// Like [`Client::send`], for one of several requests with a common limit.
    pub(super) async fn change(
        &self,
        turn: SemaphorePermit<'_>,
        method: Method,
        path: &str,
        body: &Value,
        limit: Limit,
    ) -> Result<Answer, NotDone> {
        let url = address(&self.base, path, &[])?;
        let mut request = with_body(method.clone(), url, body);
        *request.timeout_mut() = Some(limit.left());
        let reply = self.exchange(turn, request, path, Failure::of_write);
        let reply = reply.await?;
        let failed = |error| NotDone {
            status: Some(reply.status),
            error,
        };
        if let Some(pause) = wait::after_refusal(&reply) {
            self.turns.pause(&reply, pause);
            return Err(failed(wait::busy_for(pause)));
        }
        if !reply.is_success() {
            let error = explain(&method, path, &reply, &self.secrets);
            return Err(failed(error));
        }
        let status = reply.status;
        if reply.body.is_empty() {
            return Ok(Answer { status, body: None });
        }
        // Whatever this is, it did not come from Jira.
        let body = serde_json::from_slice(&reply.body);
        let body = body.map_err(|_| Failure::Lost.of_write())?;
        Ok(Answer {
            status,
            body: Some(body),
        })
    }

    /// Text from an answer, safe to show.
    pub(super) fn presentable(&self, text: &str) -> String {
        presentable(text, &self.secrets)
    }

    /// Sends one request with the login. Its turn lasts until the answer is here.
    async fn exchange(
        &self,
        _turn: SemaphorePermit<'_>,
        mut request: Request,
        path: &str,
        failed: fn(Failure) -> PortError,
    ) -> Result<Reply, PortError> {
        let method = request.method().clone();
        request.headers_mut().insert(ACCEPT, JSON);
        let login = self.login.clone();
        request.headers_mut().insert(AUTHORIZATION, login);
        let reply = self.web.send(request).await.map_err(failed)?;
        self.note_outdated(&method, path, &reply);
        Ok(reply)
    }

    /// Logs once per address that Jira removed it or is going to.
    fn note_outdated(&self, method: &Method, path: &str, reply: &Reply) {
        let header = |name| {
            let value = reply.headers.get(name)?;
            let text = String::from_utf8_lossy(value.as_bytes());
            Some(presentable(&text, &self.secrets))
        };
        let since = header("Deprecation");
        if since.is_none() && reply.status != 410 {
            return;
        }
        let address = format!("{method} {}", shape(path));
        let mut outdated = self.outdated.lock().unwrap_or_else(PoisonError::into_inner);
        if !outdated.insert(address.clone()) {
            return;
        }
        if reply.status == 410 {
            tracing::warn!("Jira removed {address}");
        } else {
            let since = since.unwrap_or_default();
            let end = header("Sunset").unwrap_or_else(|| "unknown".into());
            tracing::warn!("Jira will remove {address}: deprecated {since}, end {end}");
        }
    }
}

fn parse<T: DeserializeOwned>(path: &str, body: &[u8]) -> Result<T, PortError> {
    serde_json::from_slice(body).map_err(|error| {
        // The text of the error can quote the answer, so it's left out.
        let (kind, line, column) = (error.classify(), error.line(), error.column());
        tracing::warn!("unexpected answer from {path}: {kind:?} at {line}:{column}");
        PortError::Other(
            "Jira's answer couldn't be read. Something else may have answered, \
             such as a proxy."
                .into(),
        )
    })
}

/// Does this on another thread. A panic goes on here.
async fn aside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    let done = spawn_blocking(work).await;
    done.unwrap_or_else(|lost| match lost.try_into_panic() {
        Ok(panic) => resume_unwind(panic),
        Err(_) => Err(PortError::Other("cruisectl is stopping.".into())),
    })
}

/// The path without IDs and keys. The first three parts name the API and its
/// version, such as `/rest/agile/1.0`.
fn shape(path: &str) -> String {
    let short = |(at, part): (usize, &str)| {
        let is_id = at > 3 && part.contains(|c: char| c.is_ascii_digit());
        if is_id { "*".into() } else { part.to_string() }
    };
    let parts: Vec<_> = path.split('/').enumerate().map(short).collect();
    parts.join("/")
}

fn with_body(method: Method, url: Url, body: &Value) -> Request {
    let mut request = Request::new(method, url);
    request.headers_mut().insert(CONTENT_TYPE, JSON);
    *request.body_mut() = Some(body.to_string().into());
    request
}
