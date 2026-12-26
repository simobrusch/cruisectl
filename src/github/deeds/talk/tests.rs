use serde_json::{Value, json};

use super::*;
use crate::domain::{PrId, RemarkId, SeenRemark, ThreadId};
use crate::github::client::Client;
use crate::github::fake::{API, Data, Fake, Reply, Seen};
use crate::github::tests::start;

const ALEX: &str = "101";
const REPLIES: &str = "/repos/shop/pay/pulls/7/comments/4000000001/replies";
const COMMENTS: &str = "/repos/shop/pay/issues/7/comments";

fn pr() -> PrId {
    PrId {
        repo: "shop/pay".into(),
        number: 7,
    }
}

fn reply(body: &str) -> Deed {
    Deed::Reply {
        pr: pr(),
        thread: ThreadId("PRRT_1".into()),
        body: body.into(),
    }
}

fn comment(body: &str) -> Deed {
    Deed::Comment {
        pr: pr(),
        body: body.into(),
    }
}

fn resolve(resolved: bool) -> Deed {
    Deed::Resolve {
        pr: pr(),
        thread: ThreadId("PRRT_1".into()),
        resolved,
        seen: ["PRRC_1", "PRRC_2"].map(seen).into(),
    }
}

fn seen(id: &str) -> SeenRemark {
    SeenRemark {
        id: RemarkId(id.into()),
        edited: None,
    }
}

/// The open conversation that the user wants to answer.
fn thread() -> Value {
    json!({
        "isResolved": false,
        "viewerCanReply": true,
        "viewerCanResolve": true,
        "viewerCanUnresolve": false,
        "pullRequest": {"id": "PR_7"},
        "comments": {"nodes": [{"fullDatabaseId": "4000000001"}]},
        "newest": newest(&[("PRRC_1", false), ("PRRC_2", false)]),
    })
}

/// The last comments, and whether Alex wrote them.
fn newest(comments: &[(&str, bool)]) -> Value {
    let node = |(id, is_own): &(&str, bool)| {
        json!({
            "id": id, "viewerDidAuthor": is_own, "lastEditedAt": null,
        })
    };
    let nodes: Vec<_> = comments.iter().map(node).collect();
    json!({"totalCount": nodes.len(), "nodes": nodes})
}

fn with(mut thread: Value, name: &str, value: impl Into<Value>) -> Value {
    thread[name] = value.into();
    thread
}

fn now(thread: &Value, pending: usize) -> Reply {
    let data = json!({
        "repository": {"pullRequest": {"id": "PR_7", "reviews": {"totalCount": pending}}},
        "node": thread,
    });
    Reply::graph(&data, &[])
}

fn alex() -> Data {
    Data::default().person("ghp_made-up-by-alex", 101, "alex")
}

async fn github(thread: &Value) -> (Fake, Client) {
    start(alex().query("ThreadNow", now(thread, 0))).await
}

async fn send(client: &Client, deed: &Deed) -> Result<Made, Failed> {
    make(&Hands::new(client, ALEX), deed).await
}

/// All that was sent to change something.
fn changes(fake: &Fake) -> Vec<Seen> {
    let mut seen = fake.seen();
    seen.retain(|seen| {
        let is_question = || {
            let body = seen.json();
            let query = body["query"].as_str();
            query.is_some_and(|query| query.starts_with("query "))
        };
        seen.method != "GET" && !is_question()
    });
    seen
}

/// Why nothing was sent for this thread.
async fn objection(thread: &Value, pending: usize, deed: &Deed) -> String {
    let (fake, client) = start(alex().query("ThreadNow", now(thread, pending))).await;
    let made = send(&client, deed).await;
    assert_eq!(changes(&fake).len(), 0);
    match made {
        Err(Failed::NotSent(why)) => why,
        other => panic!("it was sent: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_goes_to_the_first_comment() {
    let (fake, client) = github(&thread()).await;
    let answer = json!({"id": 4_000_000_009_u64, "node_id": "PRRC_9"});
    fake.on("POST", API, REPLIES, Reply::json(201, &answer));

    let made = send(&client, &reply("Yes, **both** stay.")).await;

    assert_eq!(made, Ok(Made::Commented(RemarkId("PRRC_9".into()))));
    let sent = changes(&fake);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].json(), json!({"body": "Yes, **both** stay."}));
}

#[tokio::test(start_paused = true)]
async fn a_comment_stands_below_the_pull_request() {
    let (fake, client) = start(alex()).await;
    let answer = json!({"id": 5, "node_id": "IC_5"});
    fake.on("POST", API, COMMENTS, Reply::json(201, &answer));

    let made = send(&client, &comment("Nice.")).await;

    assert_eq!(made, Ok(Made::Commented(RemarkId("IC_5".into()))));
    assert_eq!(changes(&fake)[0].json(), json!({"body": "Nice."}));
}

/// GitHub took it, but doesn't say which comment it is now.
#[tokio::test(start_paused = true)]
async fn a_comment_without_a_name_has_to_be_looked_for() {
    let (fake, client) = start(alex()).await;
    fake.on("POST", API, COMMENTS, Reply::json(201, &json!({})));

    let made = send(&client, &comment("Nice.")).await;

    assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
}

#[tokio::test(start_paused = true)]
async fn a_pending_review_is_named_first() {
    let why = objection(&thread(), 1, &reply("Yes.")).await;
    assert_eq!(
        why,
        "You began a review on GitHub and didn't send it. Until then, GitHub takes no answer. \
         Open the pull request in the browser and send or delete the review."
    );
}

#[tokio::test(start_paused = true)]
async fn what_can_not_be_changed_is_said_before_anything_is_sent() {
    let (closes, opens) = (resolve(true), resolve(false));
    let resolved = with(thread(), "isResolved", true);
    for (thread, deed, expected) in [
        (
            with(thread(), "viewerCanReply", false),
            reply("Yes."),
            "GitHub lets nobody answer here, or not you. The conversation may be locked.",
        ),
        (
            with(thread(), "viewerCanResolve", false),
            closes.clone(),
            "GitHub doesn't let you resolve this conversation.",
        ),
        (
            resolved.clone(),
            closes.clone(),
            "Somebody has resolved this conversation already.",
        ),
        (
            resolved,
            opens.clone(),
            "GitHub doesn't let you reopen this conversation.",
        ),
        (
            thread(),
            opens,
            "Somebody has reopened this conversation already.",
        ),
        (
            Value::Null,
            reply("Yes."),
            "This conversation isn't on GitHub any more. Look at it again.",
        ),
        (
            with(thread(), "pullRequest", json!({"id": "PR_8"})),
            closes,
            "This conversation isn't on GitHub any more. Look at it again.",
        ),
    ] {
        assert_eq!(objection(&thread, 0, &deed).await, expected);
    }
}

/// An unsent review keeps nobody from ending a conversation.
#[tokio::test(start_paused = true)]
async fn a_conversation_is_resolved_and_opened_again() {
    let opened = with(
        with(thread(), "isResolved", true),
        "viewerCanUnresolve",
        true,
    );
    for (before, resolved, name, field) in [
        (thread(), true, "ResolveThread", "resolveReviewThread"),
        (opened, false, "ReopenThread", "unresolveReviewThread"),
    ] {
        let data = json!({field: {"thread": {"isResolved": resolved}}});
        let data = alex()
            .query("ThreadNow", now(&before, 1))
            .query(name, Reply::graph(&data, &[]));
        let (fake, client) = start(data).await;

        assert_eq!(send(&client, &resolve(resolved)).await, Ok(Made::Done));

        let sent = changes(&fake);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].json()["variables"], json!({"thread": "PRRT_1"}));
    }
}

/// They would be settled although nobody has read them.
#[tokio::test(start_paused = true)]
async fn a_comment_that_came_since_is_not_resolved_along() {
    let since = "Somebody has written here since. Look at it again.";
    let (one, two) = (("PRRC_1", false), ("PRRC_2", false));
    let mut unknown = newest(&[one, two]);
    unknown["nodes"][1] = Value::Null;
    let mut long = newest(&[("PRRC_60", false)]);
    long["totalCount"] = json!(60);
    let longer = "This conversation is longer than cruisectl reads. Resolve it in the browser.";
    for (newest, why) in [
        (newest(&[one, two, ("PRRC_3", false)]), since),
        // The own answer doesn't hide it.
        (newest(&[two, ("PRRC_3", false), ("PRRC_4", true)]), since),
        (newest(&[]), since),
        (unknown, since),
        (long, longer),
    ] {
        let thread = with(thread(), "newest", newest);
        assert_eq!(objection(&thread, 0, &resolve(true)).await, why);
    }
}

/// Nobody has read the new text, wherever it stands.
#[tokio::test(start_paused = true)]
async fn a_text_that_was_changed_since_is_not_resolved_along() {
    let (early, late) = ("2026-12-23T08:00:00Z", "2026-12-23T09:00:00Z");
    let edited = |n: usize, at: Value| {
        let mut newest = newest(&[("PRRC_1", false), ("PRRC_2", false)]);
        newest["nodes"][n]["lastEditedAt"] = at;
        with(thread(), "newest", newest)
    };
    let since = "A comment here was changed since. Look at it again.";
    for n in [0, 1] {
        let thread = edited(n, json!(late));
        assert_eq!(objection(&thread, 0, &resolve(true)).await, since);
    }

    // The same text is the one that the user saw.
    let mut saw = resolve(true);
    if let Deed::Resolve { seen, .. } = &mut saw {
        seen[1].edited = Some(early.parse().expect("a time"));
    }
    assert_eq!(objection(&edited(1, json!(late)), 0, &saw).await, since);
    let data = json!({"resolveReviewThread": {"thread": {"isResolved": true}}});
    let data = alex()
        .query("ThreadNow", now(&edited(1, json!(early)), 0))
        .query("ResolveThread", Reply::graph(&data, &[]));
    let (_fake, client) = start(data).await;
    assert_eq!(send(&client, &saw).await, Ok(Made::Done));
}

#[tokio::test(start_paused = true)]
async fn an_own_answer_does_not_keep_anybody_from_resolving() {
    let newest = newest(&[("PRRC_1", false), ("PRRC_2", false), ("PRRC_3", true)]);
    let data = json!({"resolveReviewThread": {"thread": {"isResolved": true}}});
    let data = alex()
        .query("ThreadNow", now(&with(thread(), "newest", newest), 0))
        .query("ResolveThread", Reply::graph(&data, &[]));
    let (_fake, client) = start(data).await;

    assert_eq!(send(&client, &resolve(true)).await, Ok(Made::Done));
}

/// Only GitHub knows whether that worked.
#[tokio::test(start_paused = true)]
async fn an_answer_with_another_state_proves_nothing() {
    let data = json!({"resolveReviewThread": {"thread": {"isResolved": false}}});
    let data = alex()
        .query("ThreadNow", now(&thread(), 0))
        .query("ResolveThread", Reply::graph(&data, &[]));
    let (_fake, client) = start(data).await;

    let made = send(&client, &resolve(true)).await;

    assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
}

/// The time of the deed, as GitHub tells it.
fn since() -> Timestamp {
    "2026-12-24T10:00:05.7Z".parse().expect("a time")
}

/// A comment of Alex that GitHub got in this second.
fn own(id: &str, second: u32, body: &str) -> Value {
    json!({
        "id": id,
        "createdAt": format!("2026-12-24T10:00:{second:02}Z"),
        "body": body,
        "viewerDidAuthor": true,
    })
}

/// What became of the deed if GitHub has these comments by now.
async fn became(comments: &[Value], total: usize, deed: &Deed) -> Found {
    let comments = json!({"totalCount": total, "nodes": comments});
    let node = json!({"isResolved": false, "comments": comments});
    let below = json!({"repository": {"pullRequest": {"comments": comments}}});
    let data = alex()
        .query("LastReplies", Reply::graph(&json!({"node": node}), &[]))
        .query("LastComments", Reply::graph(&below, &[]));
    let (fake, client) = start(data).await;
    let sent = Sent {
        since: Some(since()),
        ..Sent::default()
    };
    let found = find(&Reader::new(client.for_user()), deed, &sent).await;
    assert_eq!(changes(&fake).len(), 0);
    found.expect("an answer")
}

#[tokio::test(start_paused = true)]
async fn a_lost_reply_is_found_again() {
    for of in [reply, comment] {
        let deed = of("Yes,\nboth stay.\n");
        // GitHub rounds down, and it can change how lines end.
        let same = own("PRRC_9", 5, "Yes,\r\nboth stay.");
        let made = Found::Made(Made::Commented(RemarkId("PRRC_9".into())));
        assert_eq!(became(std::slice::from_ref(&same), 1, &deed).await, made);

        let earlier = own("PRRC_1", 4, "Yes,\nboth stay.");
        let other = own("PRRC_2", 9, "No.");
        let stranger = with(same.clone(), "viewerDidAuthor", false);
        let draft = with(same.clone(), "state", "PENDING");
        let others = [earlier, other, stranger, draft];
        assert_eq!(became(&others, 4, &deed).await, Found::NotMade(None));

        let twice = [same.clone(), own("PRRC_10", 6, "Yes,\nboth stay.")];
        assert_eq!(became(&twice, 2, &deed).await, Found::Unclear);
    }
}

#[tokio::test(start_paused = true)]
async fn what_nobody_can_tell_stays_unclear() {
    let of_now = |id: usize| own(&id.to_string(), 9, "Something else");
    let many: Vec<_> = (0..100).map(of_now).collect();
    let deed = reply("Yes.");
    assert_eq!(became(&many, 100, &deed).await, Found::NotMade(None));
    assert_eq!(
        became(&many, 101, &deed).await,
        Found::Unclear,
        "it may be among the ones before"
    );

    // The log keeps no text, so after a new start only the time is known.
    let without_text = reply("");
    assert_eq!(became(&many[..1], 1, &without_text).await, Found::Unclear);
    assert_eq!(became(&[], 0, &without_text).await, Found::NotMade(None));
    let of_others = |id: usize| with(of_now(id), "viewerDidAuthor", false);
    let others: Vec<_> = (0..100).map(of_others).collect();
    assert_eq!(
        became(&others, 100, &without_text).await,
        Found::NotMade(None)
    );
    assert_eq!(
        became(&others, 150, &without_text).await,
        Found::Unclear,
        "it may be among the ones before"
    );
}

#[tokio::test(start_paused = true)]
async fn the_state_tells_whether_a_conversation_was_resolved() {
    let is_resolved = became(&[], 0, &resolve(true)).await;
    assert_eq!(is_resolved, Found::NotMade(None));
    let is_open = became(&[], 0, &resolve(false)).await;
    assert_eq!(is_open, Found::Made(Made::Done));
}

#[tokio::test(start_paused = true)]
async fn a_conversation_that_is_gone_tells_nothing() {
    let data = alex().query(
        "LastReplies",
        Reply::graph(&json!({"node": null}), &[("NOT_FOUND", "node")]),
    );
    let (_fake, client) = start(data).await;
    let on = Reader::new(client.for_user());
    let sent = Sent {
        since: Some(since()),
        ..Sent::default()
    };
    for deed in [reply("Yes."), resolve(true)] {
        let found = find(&on, &deed, &sent).await;
        assert!(
            !matches!(found, Ok(Found::Made(_) | Found::NotMade(_))),
            "{found:?}"
        );
    }
}
