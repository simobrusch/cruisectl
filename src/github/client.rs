//! Asks GitHub and changes things there, with the login of one person.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use reqwest::header::{ETAG, HeaderValue, IF_NONE_MATCH};
use reqwest::{Request, Url};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::budget::{Api, Pace};
use super::error::{Failed, explain, explain_change, is_too_late, read_failed, sso, unreadable};
use super::found::{Found, Missing};
use super::graphql::{Trouble, answer, halved, is_question};
use super::keys::{Keys, Locked};
use super::line::{Line, Whose, get, with_body};
use super::login::{Held, blocked};
use super::logs::{self, LogPart};
use super::memory::Memory;
use super::pages::{Page, goes_on, is_incomplete, lacks_some, next};
use crate::domain::Person;
use crate::http::aside::aside;
use crate::http::web::{REQUEST_LIMIT, Reply};
use crate::secrets::Secret;

pub use super::writing::Answer;

/// GitHub gives no more at once.
const PER_PAGE: usize = 100;
/// A list whose pages are nearly empty must come to an end too.
const MOST_PAGES: usize = 50;

/// Clones share the login, the limits and what was read.
#[derive(Clone)]
pub struct Client {
    pub(super) shared: Arc<Shared>,
    whose: Whose,
    /// See [`Client::until`].
    until: Option<Instant>,
}

pub(super) struct Shared {
    pub line: Line,
    pub keys: Keys,
    memory: Memory,
}

/// An answer, and whether it is another one than last time.
#[derive(Debug, PartialEq, Eq)]
pub enum Fresh<T> {
    New(Arc<Found<T>>),
    Same(Arc<Found<T>>),
}

impl<T> Fresh<T> {
    pub fn into_inner(self) -> Arc<Found<T>> {
        let (Self::New(value) | Self::Same(value)) = self;
        value
    }
}

/// An answer with the login that asked for it.
struct Heard {
    reply: Reply,
    held: Arc<Held>,
}

impl AsRef<Reply> for Heard {
    fn as_ref(&self) -> &Reply {
        &self.reply
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Client");
        shown.field("whose", &self.whose).finish_non_exhaustive()
    }
}

impl Client {
    pub(super) fn new(line: Line, keys: Keys) -> Self {
        let memory = Memory::default();
        Self {
            shared: Arc::new(Shared { line, keys, memory }),
            whose: Whose::Nobody,
            until: None,
        }
    }

    /// The same client for something that the user waits for. It doesn't stand in
    /// line behind what nobody waits for.
    #[must_use]
    pub fn for_user(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            whose: Whose::User,
            until: self.until,
        }
    }

    /// The same client for several reads that have to be over by then together.
    #[must_use]
    pub fn until(&self, end: Instant) -> Self {
        Self {
            until: Some(end),
            ..self.clone()
        }
    }

    fn end(&self) -> Instant {
        let end = self.whose.end();
        self.until.map_or(end, |until| end.min(until))
    }

    /// Whose login every request goes out with. This never changes: if `gh` gets
    /// the login of somebody else, this client stops.
    pub fn me(&self) -> &Person {
        self.shared.keys.me()
    }

    /// Whether the requests go out with this token.
    pub(super) fn has_token(&self, token: &Secret) -> bool {
        self.token().expose() == token.expose()
    }

    /// The token that the requests go out with.
    pub fn token(&self) -> Secret {
        self.shared.keys.token()
    }

    /// How much to ask for while nobody waits.
    pub fn pace(&self, api: Api) -> Pace {
        self.shared.line.budget.pace(api)
    }

    /// The user asked for it, so a login that GitHub refused is tried once more.
    pub fn try_login_again(&self) {
        self.shared.keys.try_again();
    }

    /// Reads something. If GitHub says that nothing changed, that costs nothing.
    pub async fn get<T: DeserializeOwned + Send + Sync + 'static>(
        &self,
        parts: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Fresh<T>, Failed> {
        let memory = &self.shared.memory;
        let url = self.shared.line.address(parts, query)?;
        let known = memory.find::<Found<T>>(&url);
        let request = || {
            let mut request = get(&url);
            if let Some((etag, _)) = &known {
                request.headers_mut().insert(IF_NONE_MATCH, etag.clone());
            }
            request
        };
        let ends = self.end();
        let heard = self.read(Api::Rest, ends, &request).await?;
        if heard.reply.status == 304 {
            let (_, answer) = known.ok_or_else(unreadable)?;
            return Ok(Fresh::Same(answer));
        }
        let reply = self.good(heard)?;
        let (size, etag) = (reply.body.len(), reply.headers.get(ETAG).cloned());
        let is_cut = lacks_some(&reply.headers) || goes_on(&reply.headers);
        let (answer, is_incomplete) = parse::<T>(reply.body).await?;
        let missing = (is_cut || is_incomplete).then_some(Missing::Items);
        let answer = Arc::new(Found::new(answer, missing));
        if let Some(etag) = etag {
            memory.keep(&url, etag, answer.clone(), size);
        }
        Ok(Fresh::New(answer))
    }

    /// What was made of the answers from here and kept with this mark. Nobody has
    /// to read and understand them again.
    pub fn kept<T: Send + Sync + 'static>(&self, parts: &[&str], mark: &str) -> Option<Arc<T>> {
        let url = self.shared.line.address(parts, &[]).ok()?;
        let (kept, made) = self.shared.memory.find::<T>(&url)?;
        (kept == mark).then_some(made)
    }

    /// Keeps it until something else is made of the answers from here, or until
    /// others need the room. `size` is in bytes.
    pub fn keep<T: Send + Sync + 'static>(
        &self,
        parts: &[&str],
        mark: &str,
        made: Arc<T>,
        size: usize,
    ) {
        let url = self.shared.line.address(parts, &[]);
        if let (Ok(url), Ok(mark)) = (url, HeaderValue::from_str(mark)) {
            self.shared.memory.keep(&url, mark, made, size);
        }
    }

    /// What time it is for GitHub. If its last answer is too old to tell, it's asked
    /// for something that counts towards no limit.
    pub async fn now(&self) -> Option<jiff::Timestamp> {
        let known = self.shared.line.time_of_github();
        if known.is_some() {
            return known;
        }
        // Every answer tells the time, also a no.
        let _ = self
            .for_user()
            .get::<IgnoredAny>(&["rate_limit"], &[])
            .await;
        self.shared.line.time_of_github()
    }

    /// Reads a list until its end, but at most this many items. If the time is over
    /// before that, or a later page takes too long, this returns what is there.
    pub async fn pages<T: DeserializeOwned + Send + 'static>(
        &self,
        parts: &[&str],
        query: &[(&str, &str)],
        most: usize,
    ) -> Result<Found<Vec<T>>, Failed> {
        let line = &self.shared.line;
        let per_page = most.clamp(1, PER_PAGE).to_string();
        let has_size = query.iter().any(|(name, _)| *name == "per_page");
        let size = [("per_page", per_page.as_str())];
        let size = if has_size { &[][..] } else { &size };
        let mut url = line.address(parts, &[query, size].concat())?;
        let mut items = Vec::new();
        let mut is_cut = false;
        let ends = self.end();
        for page in 0..MOST_PAGES {
            let heard = match self.read(Api::Rest, ends, &|| get(&url)).await {
                Err(error) if page > 0 && is_over(&error, ends) => break,
                heard => heard?,
            };
            let reply = self.good(heard)?;
            let after = next(&reply.headers, &line.base)?;
            is_cut |= lacks_some(&reply.headers);
            let (Page(page), is_incomplete) = parse::<Page<T>>(reply.body).await?;
            items.extend(page);
            is_cut |= is_incomplete || items.len() > most;
            items.truncate(most);
            match after {
                Some(after) if items.len() < most => url = after,
                after => {
                    is_cut |= after.is_some();
                    return Ok(Found::new(items, is_cut.then_some(Missing::Items)));
                }
            }
        }
        Ok(Found::Part(items, Missing::Items))
    }

    /// Asks a question in GraphQL. If that takes GitHub too long, it's asked once
    /// more with half as many items per page, which the variable `first` holds.
    pub async fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        query: &'static str,
        variables: Value,
    ) -> Result<Found<T>, Failed> {
        if !is_question(query) {
            let text = "cruisectl asked GitHub in a wrong way, so nothing was sent. \
                        Please report this.";
            return Err(Failed::Refused(text.into()));
        }
        let line = &self.shared.line;
        let url = line.address(&["graphql"], &[])?;
        let ends = self.end();
        let mut heard = self.question(&url, query, &variables, ends).await?;
        if matches!(heard.reply.status, 502 | 504)
            && let Some(smaller) = halved(&variables)
        {
            heard = self.question(&url, query, &smaller, ends).await?;
        }
        let held = heard.held.clone();
        let mut reply = self.good(heard)?;
        let body = std::mem::take(&mut reply.body);
        let size = body.len();
        let sso = sso(&reply.headers, &line.host, &held.pass.secrets);
        let is_cut = lacks_some(&reply.headers);
        let work = move || answer(&body, sso.as_ref(), is_cut, &held.pass.secrets);
        let answer = aside(size, work).await;
        match answer.unwrap_or_else(|| Err(Trouble::Other(stopping()))) {
            Ok(answer) => {
                line.went_well(Api::GraphQl);
                Ok(answer)
            }
            Err(Trouble::Limit) => Err(line.limited(Api::GraphQl, &reply)),
            Err(Trouble::Other(error)) => Err(error),
        }
    }

    async fn question(
        &self,
        url: &Url,
        query: &str,
        variables: &Value,
        ends: Instant,
    ) -> Result<Heard, Failed> {
        let body = json!({"query": query, "variables": variables});
        let request = || with_body(reqwest::Method::POST, url, &body);
        self.read(Api::GraphQl, ends, &request).await
    }

    /// Reads a log or a part of it. GitHub only names its address, which is on
    /// another host and good for a minute. That host gets no login.
    pub async fn log(&self, parts: &[&str], range: Option<Range<u64>>) -> Result<LogPart, Failed> {
        let line = &self.shared.line;
        let url = line.address(parts, &[])?;
        let ends = self.end();
        let heard = self.read(Api::Rest, ends, &|| get(&url)).await?;
        if heard.reply.status != 302 {
            let is_gone = heard.reply.status == 410;
            return Err(match self.good(heard) {
                Err(Failed::Refused(_)) if is_gone => Failed::NotFound,
                Err(failed) => failed,
                Ok(_) => unreadable(),
            });
        }
        let api = line.base.host_str().unwrap_or_default();
        let place = logs::place(&heard.reply, line.web.scheme(), api)?;
        let mut request = logs::request(&place, range.as_ref());
        let left = ends.saturating_duration_since(Instant::now());
        *request.timeout_mut() = Some(left.min(REQUEST_LIMIT));
        let reply = line.outside.send(request).await.map_err(logs::failed)?;
        logs::part(reply, range)
    }

    /// Sends a read with the login. If GitHub refuses it, a new one is looked for
    /// once.
    async fn read(
        &self,
        api: Api,
        ends: Instant,
        request: &(dyn Fn() -> Request + Sync),
    ) -> Result<Heard, Failed> {
        let Shared { line, keys, .. } = &*self.shared;
        line.patiently(api, ends, || async {
            let mut is_refused = false;
            loop {
                let ready = keys.ready(line, api, self.whose, ends).await;
                let (held, turn) = ready.map_err(Locked::for_read)?;
                let sent = line.send(turn, &held.pass, api, request(), ends).await;
                let reply = sent.map_err(read_failed)?;
                if reply.status != 401 {
                    return Ok(Heard { reply, held });
                }
                if is_refused {
                    return Err(keys.refuse(&held, &line.host).for_read());
                }
                is_refused = true;
                keys.expire(&held);
            }
        })
        .await
    }

    /// The answer, if it is one.
    fn good(&self, heard: Heard) -> Result<Reply, Failed> {
        let Heard { reply, held } = heard;
        if reply.is_success() {
            return Ok(reply);
        }
        Err(self.shared.failure(&reply, &held))
    }
}

impl Shared {
    /// What an answer without success means. A problem with the login stops
    /// everything that comes later.
    pub fn failure(&self, reply: &Reply, held: &Held) -> Failed {
        match blocked(reply) {
            Some(blocked) => self.keys.lock(blocked, false).for_read(),
            None => explain(reply, &self.line.host, &held.pass.secrets),
        }
    }

    /// The same for a change.
    pub fn refusal(&self, reply: &Reply, held: &Held) -> Failed {
        match blocked(reply) {
            Some(blocked) => self.keys.lock(blocked, false).for_change(),
            None => explain_change(reply, &self.line.host, &held.pass.secrets),
        }
    }
}

/// Whether a list ends here because of the time: GitHub took too long for this
/// page, or nothing is left before `ends`. A limit is longer than that, or it would
/// have been waited for. Everything else has a meaning of its own.
pub(super) fn is_over(error: &Failed, ends: Instant) -> bool {
    match error {
        Failed::Limit { .. } => true,
        Failed::NoAnswer(_) | Failed::NotSent(_) => is_too_late(error) || Instant::now() >= ends,
        _ => false,
    }
}

/// The answer, and whether GitHub gave up before it was complete.
async fn parse<T>(body: Vec<u8>) -> Result<(T, bool), Failed>
where
    T: DeserializeOwned + Send + 'static,
{
    let parsed = aside(body.len(), move || {
        let parsed = serde_json::from_slice(&body);
        let parsed = parsed.map(|answer| (answer, is_incomplete(&body)));
        parsed.map_err(|error| {
            // The text of the error can quote the answer, so it's left out.
            let (kind, line, column) = (error.classify(), error.line(), error.column());
            tracing::warn!("unexpected answer from GitHub: {kind:?} at {line}:{column}");
            unreadable()
        })
    });
    parsed.await.unwrap_or_else(|| Err(stopping()))
}

fn stopping() -> Failed {
    Failed::NoAnswer("cruisectl is stopping.".into())
}
