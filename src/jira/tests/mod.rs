//! The client against the fake server. Time is paused, so waiting costs none.

mod changes;
mod errors;
mod limits;
mod login;
mod network;
mod reading;
pub(super) mod secrets;
mod waiting;
mod writes;

use reqwest::{Method, Request};
use serde::Deserialize;
use serde_json::json;

use super::client::Client;
use super::fake::{Fake, Reply, SITE};
use super::web;
use crate::http::web::Web;
use crate::ports::PortError;
use crate::secrets::Secret;

const EMAIL: &str = "alex@example.com";
const TOKEN: &str = "made-up-token";
/// `alex@example.com:made-up-token`
const LOGIN: &str = "Basic YWxleEBleGFtcGxlLmNvbTptYWRlLXVwLXRva2Vu";
const STORY: &str = "/rest/api/3/issue/10001";
const BOARD: &str = "/rest/agile/1.0/board/7";
const REASON: &str = "X-Seraph-LoginReason";

#[derive(Debug, PartialEq, Deserialize)]
struct Named {
    name: String,
}

fn named(name: &str) -> Reply {
    Reply::json(200, &json!({ "name": name }))
}

fn client(fake: &Fake) -> Client {
    let web = Web::to_fake(fake);
    let base = web::site(&web, SITE).expect("a site");
    Client::new(web, base, EMAIL, &Secret::new(TOKEN))
}

/// Reads `path` from a server that has these answers for it.
async fn read(path: &str, replies: Vec<Reply>) -> (Result<Named, PortError>, Fake) {
    let fake = Fake::start();
    for reply in replies {
        fake.on("GET", SITE, path, reply);
    }
    (client(&fake).get(path, &[]).await, fake)
}

async fn read_error(path: &str, reply: Reply) -> PortError {
    let (result, fake) = read(path, vec![reply]).await;
    assert_eq!(fake.seen().len(), 1, "it asks once");
    result.expect_err("should fail")
}

/// Writes to a server that has these answers.
async fn write(replies: Vec<Reply>) -> (Result<super::Answer, PortError>, Fake) {
    let fake = Fake::start();
    for reply in replies {
        fake.on("POST", SITE, STORY, reply);
    }
    let body = json!({"name": "Alex"});
    (client(&fake).send(Method::POST, STORY, &body).await, fake)
}
