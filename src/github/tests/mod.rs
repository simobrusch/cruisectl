//! The client against the fake server. Where no program runs, time is paused, so
//! waiting costs none.

mod changes;
mod ends;
mod failure;
mod failure_trouble;
mod gh;
mod graphql;
mod lacks;
mod limits;
mod login;
mod logs;
mod reading;
mod renewal;
mod secrets;
mod trouble;
mod waiting;
mod writing;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::client::Client;
use super::error::Failed;
use super::fake::{API, Data, Fake, Reply, Seen};
use super::found::{Denied, Found, Missing};
use super::gh::Gh;
use super::line::Webs;
use super::login::{Token, connect_over};
use crate::engine::log::Hidden;
use crate::http::web::Web;
use crate::secrets::Secret;

const MINE: &str = "ghp_made-up-by-alex";
const ALEX: &str = "101";
const REPO: [&str; 3] = ["repos", "shop", "pay"];
const PAY: &str = "/repos/shop/pay";

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Named {
    name: String,
}

fn alex() -> Data {
    Data::default().person(MINE, 101, "alex")
}

pub(crate) use super::repos::tests::node;

/// A `gh` that isn't installed. The real one must never run here.
pub(crate) fn no_gh() -> Gh {
    Gh::of(vec!["/nowhere/gh".into()])
}

pub(crate) fn web(fake: &Fake) -> Webs {
    let web = Web::unpacking_to_fake(fake);
    Webs {
        api: web.clone(),
        outside: web,
        clock: up,
        hidden: Hidden::default(),
    }
}

thread_local! {
    /// How long the computer is on. Every test has a thread of its own.
    static UP: Cell<Duration> = const { Cell::new(Duration::from_secs(5_000)) };
}

fn up() -> Duration {
    UP.get()
}

/// Asleep or not.
pub(super) fn pass(seconds: u64) {
    UP.set(UP.get() + Duration::from_secs(seconds));
}

/// A client with a token of its own.
async fn client(fake: &Fake) -> Client {
    let token = Token::Own(Secret::new(MINE));
    let connected = connect_over(web(fake), &no_gh(), "github.com", token).await;
    connected.expect("should connect").client
}

pub(super) async fn start(data: Data) -> (Fake, Client) {
    let fake = Fake::start();
    fake.hold(data);
    let client = client(&fake).await;
    (fake, client)
}

/// A client, and a repo that has these answers for it.
async fn repo(replies: Vec<Reply>) -> (Fake, Client) {
    let (fake, client) = start(alex()).await;
    for reply in replies {
        fake.on("GET", API, PAY, reply);
    }
    (fake, client)
}

async fn read(client: &Client) -> Result<Named, Failed> {
    let repo = client.get::<Named>(&REPO, &[]).await?;
    Ok(whole(repo.into_inner().as_ref().clone()))
}

fn whole<T>(found: Found<T>) -> T {
    let (value, missing) = found.split();
    assert_eq!(missing, None);
    value
}

fn pay() -> Reply {
    Reply::json(200, &json!({"name": "pay"}))
}

/// Everything but the question who is logged in.
fn asked(fake: &Fake) -> Vec<Seen> {
    let is_other = |seen: &Seen| seen.url.path() != "/user";
    fake.seen().into_iter().filter(is_other).collect()
}
