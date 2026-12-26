//! Changes things on GitHub, in the name of the person whom the user saw.

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, Request, Url};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep_until, timeout_at};

use super::budget::Api;
use super::client::{Client, Shared};
use super::error::{Failed, sso, write_failed};
use super::found::Found;
use super::graphql::{Changed, result};
use super::keys::Locked;
use super::line::{Whose, in_line, with_body};
use super::login::Held;
use crate::http::web::{Failure, Reply};

/// For everything that one change needs.
pub(super) const WHOLE: Duration = Duration::from_secs(18);
/// A change is only sent while this much time is left for its answer.
const FOR_THE_ANSWER: Duration = Duration::from_secs(5);
/// GitHub wants a second between two changes.
const BETWEEN: Duration = Duration::from_secs(1);

/// What GitHub said to a change that it made or took on.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// 202 means that it isn't done yet.
    pub status: u16,
    pub body: Option<Value>,
}

/// An answer with the login that the change went out with.
struct Written {
    reply: Reply,
    held: Arc<Held>,
}

impl Client {
    /// Changes something in the name of the person with the ID `me`. If the login
    /// is somebody else's, nothing is sent.
    ///
    /// It is sent once: GitHub can't tell a repeated change from a second one. Only
    /// if GitHub refuses the login itself, it goes out again with a new token of the
    /// same person. [`Failed::NoAnswer`] means that nobody knows whether the change
    /// was made.
    pub async fn send(
        &self,
        me: &str,
        method: Method,
        parts: &[&str],
        body: &Value,
    ) -> Result<Answer, Failed> {
        self.send_until(None, me, method, parts, body).await
    }

    /// Like [`Client::send_until`], but a refusal comes back as an answer if `is_answer` is
    /// true for its status and its body.
    pub async fn send_or(
        &self,
        me: &str,
        method: Method,
        parts: &[&str],
        body: &Value,
        is_answer: fn(u16, &Value) -> bool,
        latest: Instant,
    ) -> Result<Answer, Failed> {
        let shared = &*self.shared;
        let url = shared.line.address(parts, &[])?;
        let request = || with_body(method.clone(), &url, body);
        let written = shared.write(me, Api::Rest, Some(latest), &request).await?;
        let status = written.reply.status;
        if !written.reply.is_success()
            && let Ok(body) = serde_json::from_slice(&written.reply.body)
            && is_answer(status, &body)
        {
            let body = Some(body);
            return Ok(Answer { status, body });
        }
        shared.answer(&written)
    }

    /// The same, but nothing goes out after `latest`, because what the caller has read
    /// before may be wrong by then. That also counts for the second time with a new token.
    pub async fn send_until(
        &self,
        latest: Option<Instant>,
        me: &str,
        method: Method,
        parts: &[&str],
        body: &Value,
    ) -> Result<Answer, Failed> {
        let shared = &*self.shared;
        let url = shared.line.address(parts, &[])?;
        let request = || with_body(method.clone(), &url, body);
        shared.answer(&shared.write(me, Api::Rest, latest, &request).await?)
    }

    /// The same for a change in GraphQL. Returns the results of its `data`, at least
    /// one of which is there. If others are missing, the errors say why.
    pub async fn change(
        &self,
        latest: Option<Instant>,
        me: &str,
        mutation: &'static str,
        variables: Value,
    ) -> Result<Found<Value>, Failed> {
        let shared = &*self.shared;
        let url: Url = shared.line.address(&["graphql"], &[])?;
        let body = json!({"query": mutation, "variables": variables});
        let request = || with_body(Method::POST, &url, &body);
        let Written { reply, held } = shared.write(me, Api::GraphQl, latest, &request).await?;
        if !reply.is_success() {
            return Err(shared.refusal(&reply, &held));
        }
        let secrets = &held.pass.secrets;
        let sso = sso(&reply.headers, &shared.line.host, secrets);
        let Changed { is_limit, result } = result(&reply.body, sso.as_ref(), secrets);
        if !is_limit {
            shared.line.went_well(Api::GraphQl);
            return result;
        }
        let limit = shared.line.limited(Api::GraphQl, &reply);
        // The limit only explains it if the change was surely not made.
        match result {
            Ok(_) | Err(Failed::NoAnswer(_)) => result,
            Err(_) => Err(limit),
        }
    }
}

impl Shared {
    fn answer(&self, Written { reply, held }: &Written) -> Result<Answer, Failed> {
        if !reply.is_success() {
            return Err(self.refusal(reply, held));
        }
        let status = reply.status;
        if reply.body.is_empty() {
            return Ok(Answer { status, body: None });
        }
        // Whatever this is, it did not come from GitHub.
        let body = serde_json::from_slice(&reply.body);
        let body = body.map_err(|_| write_failed(Failure::Lost))?;
        Ok(Answer {
            status,
            body: Some(body),
        })
    }

    async fn write(
        &self,
        me: &str,
        api: Api,
        true_until: Option<Instant>,
        request: &(dyn Fn() -> Request + Sync),
    ) -> Result<Written, Failed> {
        let ends = Instant::now() + WHOLE;
        let (line, keys) = (&self.line, &self.keys);
        // Later, there isn't enough time left for the answer.
        let latest = ends - FOR_THE_ANSWER;
        // One change after another, with the pause between them.
        let lock_until = true_until.map_or(latest, |until| until.min(latest));
        let is_too_late = || true_until.is_some_and(|until| Instant::now() >= until);
        let changed = timeout_at(lock_until, line.changed.lock()).await;
        let mut changed = changed.map_err(|_| if is_too_late() { too_old() } else { in_line() })?;
        let mut is_refused = false;
        loop {
            if let Some(last) = *changed {
                sleep_until(last + BETWEEN).await;
            }
            let ready = keys.ready(line, api, Whose::User, latest).await;
            let (held, turn) = ready.map_err(Locked::for_change)?;
            belongs_to(&held, me)?;
            if is_too_late() {
                return Err(too_old());
            }
            // Also counts if the caller gives up during the request.
            *changed = Some(Instant::now());
            let sent = line.send(turn, &held.pass, api, request(), ends).await;
            *changed = Some(Instant::now());
            let reply = sent.map_err(write_failed)?;
            if reply.status != 401 {
                line.after_change(api, &reply)?;
                if api == Api::Rest && reply.is_success() {
                    line.went_well(api);
                }
                return Ok(Written { reply, held });
            }
            if is_refused {
                return Err(keys.refuse(&held, &line.host).for_change());
            }
            is_refused = true;
            keys.expire(&held);
        }
    }
}

fn too_old() -> Failed {
    Failed::NotSent("The last look at GitHub is too old by now. Try again.".into())
}

fn belongs_to(held: &Held, me: &str) -> Result<(), Failed> {
    if held.owner.id == me {
        return Ok(());
    }
    Err(Failed::NotSent(format!(
        "GitHub knows you as {} now, so nothing was sent. Look at it again.",
        held.owner.name
    )))
}
