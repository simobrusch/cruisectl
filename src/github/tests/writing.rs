//! Changes, which are sent once.

use std::time::Duration;

use reqwest::Method;
use tokio::time::Instant;

use super::*;
use crate::github::client::Answer;

const MERGE: [&str; 6] = ["repos", "shop", "pay", "pulls", "7", "merge-async"];
const MERGE_PATH: &str = "/repos/shop/pay/pulls/7/merge-async";
const RESOLVE: &str = "mutation Resolve($id: ID!) { resolve(id: $id) { ok } }";

async fn merge(client: &Client, me: &str) -> Result<Answer, Failed> {
    let body = json!({"sha": "abc"});
    client.send(me, Method::PUT, &MERGE, &body).await
}

/// Sends a change to a server that has this answer first and a good one later.
async fn write(reply: Reply) -> Result<Answer, Failed> {
    let (fake, client) = start(alex()).await;
    fake.on("PUT", API, MERGE_PATH, reply);
    fake.on("PUT", API, MERGE_PATH, Reply::json(200, &json!({})));
    let answer = merge(&client, ALEX).await;
    assert_eq!(asked(&fake).len(), 1, "it is sent once");
    answer
}

#[tokio::test(start_paused = true)]
async fn a_change_arrives_with_its_answer() {
    let (fake, client) = start(alex()).await;
    fake.on(
        "PUT",
        API,
        MERGE_PATH,
        Reply::json(202, &json!({"uuid": "x"})),
    );

    let answer = merge(&client, ALEX).await.expect("an answer");

    assert_eq!(answer.status, 202);
    assert_eq!(answer.body, Some(json!({"uuid": "x"})));
    assert_eq!(asked(&fake)[0].json(), json!({"sha": "abc"}));
    let empty = write(Reply::text(204, "")).await.expect("an answer");
    assert_eq!(empty.body, None);
}

#[tokio::test(start_paused = true)]
async fn a_write_is_sent_once() {
    let good = || Reply::json(200, &json!({"merged": true}));
    let unclear = [
        good().lost(),
        good().cut(),
        good().after(Duration::from_secs(60)),
        Reply::text(200, "<html>"),
        Reply::text(500, ""),
        Reply::text(502, ""),
        Reply::text(503, ""),
        Reply::text(503, "").header("Retry-After", "1"),
        // Nobody knows what these say about the change.
        Reply::text(408, ""),
        Reply::text(499, ""),
    ];
    for reply in unclear {
        let error = write(reply).await.expect_err("should fail");
        assert!(matches!(error, Failed::NoAnswer(_)), "{error:?}");
    }

    let limits = [
        Reply::says(429, "Slow down."),
        Reply::says(403, "You have exceeded a secondary rate limit."),
    ];
    for reply in limits {
        let error = write(reply).await.expect_err("should fail");
        assert!(matches!(error, Failed::Limit { .. }), "{error:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_newer_head_is_a_conflict() {
    let text = "Head branch was modified. Review and try the merge again.";

    let error = write(Reply::says(409, text)).await;

    assert_eq!(
        error.expect_err("should fail"),
        Failed::Conflict(text.into())
    );
}

#[tokio::test(start_paused = true)]
async fn a_refusal_says_all_that_github_says() {
    let body = json!({
        "message": "Validation Failed",
        "errors": ["Too long", {"message": "No commits"}, {"field": "base", "code": "invalid"}],
    });

    let error = write(Reply::json(422, &body)).await;

    let text = "Validation Failed: Too long; No commits; base: invalid";
    assert_eq!(
        error.expect_err("should fail"),
        Failed::Refused(text.into())
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_for_someone_else() {
    let (fake, client) = start(alex()).await;

    let sent = merge(&client, "102").await;
    let changed = client.change(None, "102", RESOLVE, json!({})).await;

    for error in [sent.err(), changed.err()] {
        assert!(matches!(error, Some(Failed::NotSent(_))), "{error:?}");
    }
    assert!(asked(&fake).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_second_is_between_two_changes() {
    let (fake, client) = start(alex()).await;
    fake.on("PUT", API, MERGE_PATH, Reply::json(200, &json!({})));

    let answers = tokio::join!(
        merge(&client, ALEX),
        merge(&client, ALEX),
        merge(&client, ALEX)
    );

    assert!(answers.0.is_ok() && answers.1.is_ok() && answers.2.is_ok());
    let times: Vec<Instant> = asked(&fake).iter().map(|seen| seen.at).collect();
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= Duration::from_secs(1));
    }
    assert_eq!(times.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_nobody_waits_for_any_more_counts_too() {
    let (fake, client) = start(alex()).await;
    let slow = Reply::json(200, &json!({})).after(Duration::from_secs(5));
    fake.on("PUT", API, MERGE_PATH, slow);

    let first = tokio::time::timeout(Duration::from_millis(100), merge(&client, ALEX)).await;
    let second = merge(&client, ALEX).await;

    assert!(first.is_err() && second.is_ok());
    let seen = asked(&fake);
    assert!(seen[1].at - seen[0].at >= Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_change_that_had_to_wait_too_long_is_not_sent() {
    let (fake, client) = start(alex()).await;
    let slow = Reply::json(200, &json!({})).after(Duration::from_secs(16));
    fake.on("PUT", API, MERGE_PATH, slow);

    let (first, second) = tokio::join!(merge(&client, ALEX), merge(&client, ALEX));

    assert!(first.is_ok(), "{first:?}");
    assert!(matches!(second, Err(Failed::NotSent(_))), "{second:?}");
    assert_eq!(asked(&fake).len(), 1);
}

async fn resolve(body: &serde_json::Value) -> Result<Found<serde_json::Value>, Failed> {
    let reply = Reply::json(200, body);
    let (fake, client) = start(alex().query("Resolve", reply)).await;
    let answer = client
        .change(None, ALEX, RESOLVE, json!({"first": 4}))
        .await;
    assert_eq!(asked(&fake).len(), 1);
    answer
}

/// An error beside a result doesn't take the change back, whatever it says.
#[tokio::test(start_paused = true)]
async fn a_change_with_a_result_was_made() {
    let done = json!({"resolve": {"ok": null}, "other": null});
    let answer = resolve(&json!({ "data": done })).await;
    assert_eq!(answer, Ok(Found::Whole(done.clone())));

    for kind in ["FORBIDDEN", "RATE_LIMITED", "INTERNAL"] {
        let error = json!({"type": kind, "path": ["other"], "message": "No."});
        let answer = resolve(&json!({"data": done, "errors": [error]})).await;

        let (data, missing) = answer.expect("it was made").split();
        assert_eq!(data, done);
        let Some(Missing::Denied(denied)) = missing else {
            panic!("the error got lost: {missing:?}");
        };
        assert_eq!((denied.len(), denied[0].path.as_str()), (1, "other"));
    }
    let answer = resolve(&json!({"data": done, "errors": "No."})).await;
    assert!(answer.is_ok_and(|x| x.split().1.is_some()));
}

#[tokio::test(start_paused = true)]
async fn only_a_known_refusal_means_that_a_change_was_not_made() {
    let none = json!({"resolve": null});
    let with = |error: serde_json::Value| json!({"data": none, "errors": [error]});
    let kind = |kind: &str| json!({"type": kind, "message": "No."});
    let code = |code: &str| json!({"extensions": {"code": code}, "message": "No."});

    for error in [
        kind("NOT_FOUND"),
        kind("FORBIDDEN"),
        kind("STALE_DATA"),
        kind("UNPROCESSABLE"),
        kind("RATE_LIMITED"),
        json!({"message": "No.", "extensions": {"saml_failure": true}}),
        code("undefinedField"),
        code("missingRequiredArguments"),
    ] {
        let answer = resolve(&with(error)).await.expect_err("should fail");
        assert!(!matches!(answer, Failed::NoAnswer(_)), "{answer:?}");
    }
    let mixed = json!({"data": none, "errors": [kind("FORBIDDEN"), kind("INTERNAL")]});
    for unclear in [
        with(kind("INTERNAL")),
        with(kind("SERVICE_UNAVAILABLE")),
        with(code("somethingNew")),
        with(json!({"message": "Something went wrong while executing your query"})),
        with(json!({"message": "We couldn't respond to your request in time"})),
        with(json!({"message": "Internal server error"})),
        with(json!("No.")),
        mixed,
        json!({"data": none}),
        json!({"data": none, "errors": "No."}),
        json!({}),
        json!([]),
    ] {
        let answer = resolve(&unclear).await.expect_err("should fail");
        assert!(
            matches!(answer, Failed::NoAnswer(_)),
            "{unclear}: {answer:?}"
        );
    }
}

/// Whatever is wrong inside a result, GitHub only finds it after the change ran.
#[tokio::test(start_paused = true)]
async fn an_error_inside_a_result_leaves_a_change_open() {
    for error in [
        json!({"type": "FORBIDDEN"}),
        json!({"type": "NOT_FOUND"}),
        json!({"type": "RATE_LIMITED"}),
        json!({"extensions": {"saml_failure": true}}),
        json!({"extensions": {"code": "undefinedField"}}),
    ] {
        for (path, is_open) in [
            (json!(["resolve"]), false),
            (json!(["resolve", "ok"]), true),
        ] {
            let mut error = error.clone();
            error["message"] = "No.".into();
            error["path"] = path;
            let body = json!({"data": {"resolve": null}, "errors": [error]});

            let answer = resolve(&body).await.expect_err("should fail");

            let says_open = matches!(answer, Failed::NoAnswer(_));
            assert_eq!(says_open, is_open, "{body}: {answer:?}");
        }
    }
}

const THEN: &str = "Tue, 05 Jan 2027 10:00:00 GMT";

fn at(date: &str) -> jiff::Timestamp {
    let told = jiff::fmt::rfc2822::DateTimeParser::new();
    told.parse_timestamp(date).expect("a time")
}

/// A client that has read something at this time of GitHub.
async fn told_at(date: &str) -> (Fake, Client) {
    let (fake, client) = repo(vec![pay().header("Date", date)]).await;
    client.get::<Named>(&REPO, &[]).await.expect("an answer");
    (fake, client)
}

/// Our own clock is most of a year behind here, and says nothing about GitHub's.
#[tokio::test(start_paused = true)]
async fn the_time_of_github_comes_from_its_answers() {
    for date in [THEN, "Mon, 05 Jan 2015 10:00:00 GMT"] {
        let (fake, client) = told_at(date).await;
        pass(59);

        let now = client.now().await.expect("known");

        assert_eq!(now.duration_since(at(date)).as_secs(), 59);
        assert_eq!(asked(&fake).len(), 1);
    }
}

/// The computer may have slept, or nothing was read for a while.
#[tokio::test(start_paused = true)]
async fn after_a_minute_github_is_asked_for_its_time() {
    let later = "Tue, 05 Jan 2027 11:00:00 GMT";
    let (fake, client) = told_at(THEN).await;
    let no = Reply::json(404, &json!({"message": "Not Found"}));
    fake.on("GET", API, "/rate_limit", no.header("Date", later));
    pass(60);

    assert_eq!(client.now().await, Some(at(later)));

    let paths: Vec<_> = asked(&fake).into_iter().map(|seen| seen.url).collect();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[1].path(), "/rate_limit");
}

#[tokio::test(start_paused = true)]
async fn an_answer_without_a_time_tells_none() {
    let (fake, client) = told_at(THEN).await;
    let without = || Reply::json(200, &json!({"name": "pay"})).header("Date", "soon");
    fake.on("GET", API, PAY, without());
    client.get::<Named>(&REPO, &[]).await.expect("an answer");
    assert_eq!(client.now().await, Some(at(THEN)));

    fake.on("GET", API, "/rate_limit", without());
    pass(60);

    assert_eq!(client.now().await, None);
}
