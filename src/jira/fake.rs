//! A Jira server for tests.

use std::sync::Arc;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::json;

use super::JiraCloud;
use super::client::Client;
use super::web;
use crate::domain::Person;
use crate::http::fake::Service;
use crate::http::web::Web;
use crate::secrets::Secret;

pub(crate) use crate::http::fake::{Reply, Seen};

pub(crate) mod create;
pub(crate) mod data;
mod edit;
pub(crate) mod posts;
mod sprints;
mod whole;
pub(crate) mod writes;

use data::Data;

pub(crate) const SITE: &str = "example.atlassian.net";
pub(crate) const API: &str = "api.atlassian.com";

pub(crate) type Fake = crate::http::fake::Fake<Data>;

/// A client of a Jira with this data, whose clock is that of the data.
pub(crate) fn cloud(data: Data) -> (Fake, JiraCloud) {
    let fake = Fake::start();
    fake.hold(data);
    let jira = cloud_on(&fake);
    (fake, jira)
}

/// Another client of the same Jira, such as after a start of the engine.
pub(crate) fn cloud_on(fake: &Fake) -> JiraCloud {
    let time = fake.edit(|data| data.clock.clone());
    let web = Web::to_fake(fake);
    let base = web::site(&web, SITE).expect("a site");
    let client = Client::new(web, base, "alex@example.com", &Secret::new("made-up-token"));
    let me = Person {
        id: "alex-1".into(),
        name: "Alex".into(),
    };
    let jira = JiraCloud::new(client, SITE, me, 7, Arc::default());
    jira.with_clock(Box::new(move || time.running()))
}

impl Service for Data {
    fn answer(&mut self, seen: &Seen) -> Option<Reply> {
        // Its own method, not this one.
        Self::answer(self, seen)
    }

    fn missing(route: &str) -> Reply {
        Reply::error(404, &format!("The fake has no answer to {route}."))
    }
}

impl Reply {
    /// Jira's usual way to say what is wrong.
    pub(crate) fn error(status: u16, message: &str) -> Self {
        Self::json(status, &json!({"errorMessages": [message], "errors": {}}))
    }
}

impl Seen {
    /// Where the login went, and what it was, such as `host alex@example.com:token`.
    pub(crate) fn login(&self) -> String {
        let header = self.headers.get("authorization").map_or("", |x| x);
        let login = header.strip_prefix("Basic ").unwrap_or_default();
        let login = BASE64_STANDARD.decode(login).expect("Base64");
        let host = self.url.host_str().unwrap_or_default();
        format!("{host} {}", String::from_utf8_lossy(&login))
    }
}
