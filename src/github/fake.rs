//! A GitHub server for tests.

mod actions;
pub(crate) mod deployments;
pub(crate) mod failures;
pub(crate) mod workflows;

use std::collections::{HashMap, VecDeque};

use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use self::actions::Actions;
use crate::http::fake::Service;

pub(crate) use crate::http::fake::{Reply, Seen};

pub(crate) const API: &str = "api.github.com";
/// Where the logs are. It must never see a login.
pub(crate) const STORAGE: &str = "logs.storage.example.net";

pub(crate) type Fake = crate::http::fake::Fake<Data>;

/// A small GitHub. It knows people by their tokens, answers reads with an `ETag`,
/// and tells questions in GraphQL apart by their names.
pub(crate) struct Data {
    /// What a login may do. GitHub says so with each answer.
    scopes: &'static str,
    people: HashMap<String, Value>,
    pages: HashMap<String, Value>,
    queries: HashMap<String, VecDeque<Reply>>,
    answers: HashMap<String, Answer>,
    pub(crate) actions: Actions,
    /// What time it is for GitHub, which every answer says. `None` if a proxy takes
    /// that out.
    pub(crate) time: Option<Timestamp>,
}

/// Makes the answer to a question from its variables.
type Answer = Box<dyn FnMut(&Value) -> Reply + Send>;

impl Default for Data {
    fn default() -> Self {
        Self {
            scopes: "gist, read:org, repo",
            people: HashMap::default(),
            pages: HashMap::default(),
            queries: HashMap::default(),
            answers: HashMap::default(),
            actions: Actions::default(),
            time: Some(Timestamp::now()),
        }
    }
}

impl Data {
    /// What every login with scopes may do.
    pub(crate) fn scopes(self, scopes: &'static str) -> Self {
        Self { scopes, ..self }
    }

    /// From now on, this token belongs to the person with this ID and login.
    pub(crate) fn person(mut self, token: &str, id: u64, login: &str) -> Self {
        self.let_in(token, id, login);
        self
    }

    pub(crate) fn let_in(&mut self, token: &str, id: u64, login: &str) {
        let person = json!({"id": id, "login": login, "name": null});
        self.people.insert(token.into(), person);
    }

    /// The token has expired.
    pub(crate) fn expire(&mut self, token: &str) {
        self.people.remove(token);
    }

    /// What GitHub has at this path.
    pub(crate) fn page(mut self, path: &str, body: Value) -> Self {
        self.put(path, body);
        self
    }

    pub(crate) fn put(&mut self, path: &str, body: Value) {
        self.pages.insert(path.into(), body);
    }

    /// The answer to the question of this name. Several are given one by one, and
    /// the last one again and again.
    pub(crate) fn query(mut self, name: &str, reply: Reply) -> Self {
        self.queries
            .entry(name.into())
            .or_default()
            .push_back(reply);
        self
    }

    /// The same if the answer depends on what is asked for.
    pub(crate) fn answers(
        mut self,
        name: &str,
        answer: impl FnMut(&Value) -> Reply + Send + 'static,
    ) -> Self {
        self.answers.insert(name.into(), Box::new(answer));
        self
    }

    /// GitHub looks for fields in the text of a question, whether the answer would
    /// have one of them or not.
    fn lacks_scope(&self, token: &str, question: &str) -> Option<Reply> {
        let may_see_teams = |scope: &str| {
            let (_, of) = scope.split_once(':').unwrap_or_default();
            matches!(of, "org" | "discussion")
        };
        let is_fine = !question.contains("on Team {")
            || !has_scopes(token)
            || self.scopes.split(", ").any(may_see_teams);
        (!is_fine).then(|| {
            let message = format!(
                "Your token has not been granted the required scopes to execute this query. \
                 The 'slug' field requires one of the following scopes: \
                 ['read:org', 'read:discussion'], but your token has only been granted \
                 the: ['{}'] scopes.",
                self.scopes
            );
            let error = json!({"type": "INSUFFICIENT_SCOPES", "message": message});
            Reply::json(200, &json!({"errors": [error]}))
        })
    }

    fn asked(&mut self, seen: &Seen) -> Option<Reply> {
        let refused = self.lacks_scope(seen.bearer()?, seen.json()["query"].as_str()?);
        if refused.is_some() {
            return refused;
        }
        let name = seen.operation()?;
        if let Some(answer) = self.answers.get_mut(&name) {
            return Some(answer(&seen.json()["variables"]));
        }
        let replies = self.queries.get_mut(&name)?;
        if replies.len() > 1 {
            replies.pop_front()
        } else {
            replies.front().cloned()
        }
    }

    fn read(&self, seen: &Seen) -> Option<Reply> {
        let page = self.pages.get(seen.url.path()).cloned();
        let page = page.map(|body| (body, None));
        let (body, next) = page.or_else(|| self.actions.read(&seen.url))?;
        // GitHub's own depend on the login as well.
        let sum = Sha256::digest(format!("{:?}{body}", seen.bearer()));
        let etag: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        let etag = format!("W/\"{etag}\"");
        let is_known = seen.headers.get("if-none-match") == Some(&etag);
        let reply = if is_known {
            Reply::text(304, "")
        } else {
            Reply::json(200, &body)
        };
        let reply = match next {
            Some(next) => reply.header("Link", &format!("<{next}>; rel=\"next\"")),
            None => reply,
        };
        Some(reply.header("ETag", &etag))
    }
}

/// As GitHub writes it in the header of an answer.
pub(crate) fn date(time: Timestamp) -> String {
    time.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// Fine-grained tokens and those of apps have rights instead, and GitHub names no
/// scopes for them.
fn has_scopes(token: &str) -> bool {
    !["github_pat_", "ghu_"]
        .iter()
        .any(|start| token.starts_with(start))
}

impl Service for Data {
    fn refuses(&mut self, seen: &Seen) -> Option<Reply> {
        let is_known = seen.bearer().is_some_and(|x| self.people.contains_key(x));
        let is_open = is_known || seen.url.host_str() == Some(STORAGE);
        (!is_open).then(|| Reply::says(401, "Bad credentials"))
    }

    fn answer(&mut self, seen: &Seen) -> Option<Reply> {
        if seen.url.host_str() != Some(API) {
            return None;
        }
        let token = seen.bearer()?;
        let person = self.people.get(token)?;
        let reply = match (seen.method.as_str(), seen.url.path()) {
            ("GET", "/user") => {
                let reply = Reply::json(200, person);
                Some(if has_scopes(token) {
                    reply.header("X-OAuth-Scopes", self.scopes)
                } else {
                    reply
                })
            }
            ("GET", "/rate_limit") => Some(Reply::json(200, &json!({}))),
            ("POST", "/graphql") => self.asked(seen),
            ("GET", _) => self.read(seen),
            _ => None,
        };
        let Some(time) = self.time else {
            return reply;
        };
        reply.map(|reply| reply.or_header("Date", &date(time)))
    }

    fn missing(_: &str) -> Reply {
        Reply::says(404, "Not Found")
    }
}

impl Reply {
    /// GitHub's usual way to say what is wrong.
    pub(crate) fn says(status: u16, message: &str) -> Self {
        Self::json(status, &json!({"message": message}))
    }

    /// How much is left, and for how many seconds.
    pub(crate) fn left(self, resource: &str, remaining: u32, seconds: i64) -> Self {
        let reset = Timestamp::now().as_second() + seconds;
        self.header("X-RateLimit-Resource", resource)
            .header("X-RateLimit-Limit", "5000")
            .header("X-RateLimit-Remaining", &remaining.to_string())
            .header("X-RateLimit-Reset", &reset.to_string())
    }

    /// An answer in GraphQL with these errors, which are pairs of type and path.
    pub(crate) fn graph(data: &Value, errors: &[(&str, &str)]) -> Self {
        let error = |(kind, path): &(&str, &str)| {
            let path: Vec<_> = path.split('.').collect();
            json!({"type": kind, "path": path, "message": format!("Something is {kind}")})
        };
        let errors: Vec<_> = errors.iter().map(error).collect();
        Self::json(200, &json!({"data": data, "errors": errors}))
    }
}

impl Seen {
    /// The token that came with the request.
    pub(crate) fn bearer(&self) -> Option<&str> {
        self.headers.get("authorization")?.strip_prefix("Bearer ")
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("JSON")
    }

    /// The name of the question or change in GraphQL.
    pub(crate) fn operation(&self) -> Option<String> {
        let body = self.json();
        let name = body["query"].as_str()?.split_whitespace().nth(1)?;
        Some(name.split(['(', '{']).next()?.to_string())
    }
}
