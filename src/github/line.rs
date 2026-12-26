//! The way to GitHub: who may send when, and what an answer means for the next
//! request. It knows no login of its own.

use std::sync::PoisonError;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use jiff::Timestamp;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderValue};
use reqwest::{Method, Request, Url};
use serde_json::Value;
use tokio::sync::{Mutex, SemaphorePermit};
use tokio::time::{Instant, sleep};

use super::budget::{Api, Budget, asked, remaining, unasked};
use super::error::{Failed, sso, words_of_github};
use super::shape::shape;
use crate::engine::log::Hidden;
use crate::http::address;
use crate::http::login::Login;
use crate::http::outdated::Outdated;
use crate::http::turns::{NoTurn, Turns};
use crate::http::wait::{Next, next, told};
use crate::http::web::{Failure, REQUEST_LIMIT, Reply, Web};
use crate::secrets::Secret;

const JSON: HeaderValue = HeaderValue::from_static("application/vnd.github+json");
const VERSION: HeaderValue = HeaderValue::from_static("2026-03-10");
/// Why GitHub refuses a review by Copilot if there were too many.
pub(super) const COPILOT_LIMIT: &str = "RATE_LIMITED";
/// How long a request may wait for its turn. A long question takes 10 seconds.
const PATIENCE: Duration = Duration::from_secs(30);
const PATIENCE_OF_USER: Duration = Duration::from_secs(15);
const WHOLE_READ: Duration = Duration::from_secs(90);
/// Somebody looks at the screen meanwhile.
pub(super) const WHOLE_READ_OF_USER: Duration = Duration::from_secs(30);
/// How long an answer tells what time it is.
const FRESH: Duration = Duration::from_secs(60);
/// After an answer that GitHub has a problem.
const FIRST_PAUSE: Duration = Duration::from_secs(2);

/// Who waits for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    Nobody,
    User,
}

impl Whose {
    /// When a whole read ends, with all that comes before and between its requests.
    pub fn end(self) -> Instant {
        let longest = match self {
            Self::Nobody => WHOLE_READ,
            Self::User => WHOLE_READ_OF_USER,
        };
        Instant::now() + longest
    }
}

/// How to reach GitHub, and other hosts that it names.
#[derive(Clone)]
pub(crate) struct Webs {
    pub api: Web,
    pub outside: Web,
    pub clock: Clock,
    /// Learns every token before it is sent.
    pub hidden: Hidden,
}

/// The time since some fixed moment. It goes on while the computer sleeps.
pub(crate) type Clock = fn() -> Duration;

/// A login, and all that has to stay hidden because of it.
pub(super) struct Pass {
    pub login: Login,
    pub secrets: Vec<Secret>,
}

pub(super) struct Line {
    pub web: Web,
    /// For addresses that GitHub names, but that aren't its own.
    pub outside: Web,
    pub base: Url,
    /// Where people open GitHub, such as `github.com`.
    pub host: String,
    everyday: Turns,
    users: Turns,
    pub budget: Budget,
    /// Limits in a row that came without a time, for each way to ask.
    refusals: [AtomicU32; 2],
    /// When the last change was over. Whoever holds this is the next one.
    pub changed: Mutex<Option<Instant>>,
    outdated: Outdated,
    /// The time of GitHub in its last answer, and when that came by `clock`.
    told: std::sync::Mutex<Option<(Timestamp, Duration)>>,
    clock: Clock,
    pub hidden: Hidden,
}

impl Line {
    pub fn new(
        Webs {
            api,
            outside,
            clock,
            hidden,
        }: Webs,
        base: Url,
        host: String,
    ) -> Self {
        Self {
            web: api,
            outside,
            base,
            host,
            // GitHub asks for one request after another.
            everyday: Turns::new(1, PATIENCE),
            users: Turns::new(1, PATIENCE_OF_USER),
            budget: Budget::default(),
            refusals: Default::default(),
            changed: Mutex::default(),
            outdated: Outdated::default(),
            told: std::sync::Mutex::default(),
            clock,
            hidden,
        }
    }

    /// What time it is for GitHub, if it has just told us. An answer is a moment old
    /// when it comes, so it can only be too early.
    pub fn time_of_github(&self) -> Option<Timestamp> {
        let last = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let (told, at) = (*last)?;
        let passed = (self.clock)().checked_sub(at)?;
        if passed >= FRESH {
            return None;
        }
        told.checked_add(passed).ok()
    }

    fn note_time(&self, reply: &Reply) {
        if let Some(told) = told(&reply.headers) {
            let mut last = self.told.lock().unwrap_or_else(PoisonError::into_inner);
            *last = Some((told, (self.clock)()));
        }
    }

    pub fn address(&self, parts: &[&str], query: &[(&str, &str)]) -> Result<Url, Failed> {
        address::address(&self.base, parts, query).ok_or_else(|| {
            Failed::Refused(
                "cruisectl built a wrong address for GitHub, so nothing was sent. \
                 Please report this."
                    .into(),
            )
        })
    }

    /// Waits until something may be sent, but not after `latest`. The turn lasts
    /// until it is dropped.
    pub async fn turn(
        &self,
        api: Api,
        whose: Whose,
        latest: Instant,
    ) -> Result<SemaphorePermit<'_>, Failed> {
        let turns = match whose {
            Whose::Nobody => &self.everyday,
            Whose::User => &self.users,
        };
        let turn = turns.next_before(latest).await.map_err(|why| match why {
            NoTurn::Pause(pause) => limit(pause),
            NoTurn::Line => in_line(),
        })?;
        match self.budget.is_empty_for(api) {
            Some(left) => Err(limit(left)),
            None => Ok(turn),
        }
    }

    /// Sends one request, whose answer has to be here before `ends`.
    pub async fn send(
        &self,
        _turn: SemaphorePermit<'_>,
        pass: &Pass,
        api: Api,
        mut request: Request,
        ends: Instant,
    ) -> Result<Reply, Failure> {
        let left = ends.saturating_duration_since(Instant::now());
        *request.timeout_mut() = Some(left.min(REQUEST_LIMIT));
        let headers = request.headers_mut();
        headers.insert(ACCEPT, JSON);
        headers.insert("X-GitHub-Api-Version", VERSION);
        let method = request.method().clone();
        let shape = shape(request.url());
        let reply = self.web.send_as(&pass.login, request).await?;
        self.budget.note(api, &reply.headers);
        self.note_time(&reply);
        let note = self
            .outdated
            .note("GitHub", &method, &shape, &reply, &pass.secrets);
        if let Some(note) = note {
            tracing::warn!("{note}");
        }
        Ok(reply)
    }

    /// Sends a read with `send`, and again while GitHub is busy for a moment and
    /// there is time before `ends`.
    pub async fn patiently<A: AsRef<Reply>, S: Future<Output = Result<A, Failed>>>(
        &self,
        api: Api,
        ends: Instant,
        send: impl Fn() -> S,
    ) -> Result<A, Failed> {
        let mut tries = 0;
        loop {
            let answer = send().await?;
            let reply = answer.as_ref();
            tries += 1;
            let next = if self.is_limit(reply) {
                let (asked, unasked) = self.refused(api, reply);
                next(tries, asked, unasked)
            } else if reply.status == 503 {
                next(
                    tries,
                    asked(&reply.headers),
                    FIRST_PAUSE * 2_u32.pow(tries - 1),
                )
            } else {
                // In GraphQL, a limit can look like a success.
                let is_good = reply.is_success() || reply.status == 304;
                if api == Api::Rest && is_good {
                    self.went_well(api);
                }
                return Ok(answer);
            };
            match next {
                Next::TryAfter(pause) if Instant::now() + pause < ends => sleep(pause).await,
                Next::TryAfter(pause) | Next::GiveUpFor(pause) => return Err(limit(pause)),
            }
        }
    }

    /// What a change has to know about a limit. It is never sent again.
    pub fn after_change(&self, api: Api, reply: &Reply) -> Result<(), Failed> {
        if self.is_limit(reply) {
            return Err(self.limited(api, reply));
        }
        // Something in between can say 503 after it has passed the change on, so
        // only the pause is certain. Trouble of Copilot stops nothing else.
        let is_pause = reply.status == 503 && reason_of_copilot(&reply.body).is_none();
        if let Some(pause) = asked(&reply.headers).filter(|_| is_pause) {
            self.pause(pause);
        }
        Ok(())
    }

    /// Stops everything that this limit is about, and says for how long.
    pub fn limited(&self, api: Api, reply: &Reply) -> Failed {
        let (asked, unasked) = self.refused(api, reply);
        limit(asked.unwrap_or(unasked))
    }

    /// Notes a limit. Returns the pause that GitHub asked for, and the one to take
    /// if it didn't.
    fn refused(&self, api: Api, reply: &Reply) -> (Option<Duration>, Duration) {
        let asked = asked(&reply.headers);
        let mut refusals = 0;
        if asked.is_none() {
            refusals = self.refusals[api as usize].fetch_add(1, Ordering::Relaxed) + 1;
        }
        let unasked = unasked(refusals);
        // An empty budget only stops its own way to ask.
        if self.budget.is_empty_for(api).is_none() {
            self.pause(asked.unwrap_or(unasked));
        }
        (asked, unasked)
    }

    fn pause(&self, pause: Duration) {
        self.everyday.pause(pause);
        self.users.pause(pause);
    }

    /// Whether GitHub wants fewer requests. A 403 can also mean that the
    /// organization wants another login, or that a right is missing. Copilot has a limit
    /// of its own for reviews, and nothing else has to wait for that.
    fn is_limit(&self, reply: &Reply) -> bool {
        match reply.status {
            429 => reason_of_copilot(&reply.body).as_deref() != Some(COPILOT_LIMIT),
            403 if sso(&reply.headers, &self.host, &[]).is_some() => false,
            403 => {
                let words = words_of_github(&reply.body, &[]).unwrap_or_default();
                remaining(&reply.headers) == Some(0)
                    || asked(&reply.headers).is_some()
                    || is_about_limit(&words)
            }
            _ => false,
        }
    }

    /// GitHub answered as usual, so the next limit is a new one.
    pub fn went_well(&self, api: Api) {
        self.refusals[api as usize].store(0, Ordering::Relaxed);
    }
}

/// Why Copilot wasn't asked for a review, in a word that GitHub keeps stable.
fn reason_of_copilot(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    body["failure_reason"].as_str().map(Into::into)
}

/// Whether these words of GitHub are about too many requests.
pub(super) fn is_about_limit(words: &str) -> bool {
    let words = words.to_lowercase();
    words.contains("rate limit") || words.contains("abuse detection")
}

/// Our own requests take too long, which is no limit of GitHub.
pub(super) fn in_line() -> Failed {
    let text = "cruisectl is still waiting for earlier requests to GitHub, so this one wasn't sent. \
                Try again later.";
    Failed::NotSent(text.into())
}

pub(super) fn limit(pause: Duration) -> Failed {
    let until = Timestamp::now() + pause;
    Failed::Limit { until }
}

pub(super) fn get(url: &Url) -> Request {
    Request::new(Method::GET, url.clone())
}

pub(super) fn with_body(method: Method, url: &Url, body: &Value) -> Request {
    let mut request = Request::new(method, url.clone());
    let json = HeaderValue::from_static("application/json");
    request.headers_mut().insert(CONTENT_TYPE, json);
    *request.body_mut() = Some(body.to_string().into());
    request
}
