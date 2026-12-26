//! The pull request 7 of `shop/pay`, for the tests of what is done with it.

use jiff::Timestamp;
use serde_json::{Value, json};

use super::make;
use crate::domain::{Deed, Made, PrId, Sha};
use crate::github::client::Client;
use crate::github::error::Failed;
use crate::github::fake::{Data, Fake, Reply, Seen};
use crate::github::reader::{Hands, Reader};
use crate::github::tests::start;
use crate::ports::{Found, Sent};

const ALEX: &str = "101";

pub(super) fn pr() -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number: 7,
    }
}

/// The commit that the user saw.
pub(super) fn head() -> Sha {
    Sha("a1".into())
}

/// The answer to a question about the pull request, with these fields.
pub(super) fn about(pr: &Value) -> Reply {
    Reply::graph(&json!({"repository": {"pullRequest": pr}}), &[])
}

/// As it is right before it is changed.
pub(super) fn now() -> Value {
    json!({
        "id": "PR_7",
        "state": "OPEN",
        "isDraft": false,
        "headRefOid": "a1",
        "viewerDidAuthor": false,
        "reviews": {"totalCount": 0},
    })
}

pub(super) fn with(mut of: Value, name: &str, value: impl Into<Value>) -> Value {
    of[name] = value.into();
    of
}

pub(super) async fn github(data: Data) -> (Fake, Client) {
    start(data.person("ghp_made-up-by-alex", 101, "alex")).await
}

pub(super) async fn send(client: &Client, deed: &Deed) -> Result<Made, Failed> {
    make(&Hands::new(client, ALEX), deed).await
}

/// Why it wasn't sent.
pub(super) async fn objection(data: Data, deed: &Deed) -> String {
    let (fake, client) = github(data).await;
    let made = send(&client, deed).await;
    assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
    match made {
        Err(Failed::NotSent(why)) => why,
        other => panic!("it was sent: {other:?}"),
    }
}

/// What a look for the deed finds. It must never change anything.
pub(super) async fn found(data: Data, deed: &Deed, id: Option<&str>) -> Found {
    let since = "2026-12-24T10:00:05.7Z".parse().expect("a time");
    found_since(data, deed, id, since).await
}

/// The same if nobody knows when the deed was sent.
pub(super) async fn found_without_time(data: Data, deed: &Deed) -> Found {
    look(data, deed, &Sent::default()).await
}

/// The same for a deed that was sent then.
pub(super) async fn found_since(
    data: Data,
    deed: &Deed,
    id: Option<&str>,
    since: Timestamp,
) -> Found {
    let sent = Sent {
        since: Some(since),
        id: id.map(Into::into),
        ..Sent::default()
    };
    look(data, deed, &sent).await
}

async fn look(data: Data, deed: &Deed, sent: &Sent) -> Found {
    let (fake, client) = github(data).await;
    let found = super::find(&Reader::new(client.for_user()), deed, sent).await;
    assert!(changes(&fake).is_empty(), "{:?}", changes(&fake));
    found.expect("an answer")
}

/// All that was sent to change something.
pub(super) fn changes(fake: &Fake) -> Vec<Seen> {
    let is_change = |seen: &Seen| match seen.url.path() {
        "/graphql" => seen.json()["query"]
            .as_str()
            .is_some_and(|text| text.starts_with("mutation")),
        _ => seen.method != "GET",
    };
    let seen = fake.seen().into_iter();
    seen.filter(is_change).collect()
}

/// The method and the path of each of them.
pub(super) fn paths(fake: &Fake) -> Vec<String> {
    let changes = changes(fake).into_iter();
    changes
        .map(|seen| format!("{} {}", seen.method, seen.url.path()))
        .collect()
}
