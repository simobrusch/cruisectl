//! What one refusal means for everything else.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use reqwest::Method;
use tokio::time::sleep;

use super::limits::{SECONDARY, is_about, pause};
use super::*;

const QUERY: &str = "query Who { name }";

fn limit() -> Reply {
    Reply::says(403, SECONDARY)
}

/// The pause after a refused read, which is over when this returns.
async fn pause_of(client: &Client) -> i64 {
    let seconds = pause(&read(client).await.expect_err("should be a limit"));
    sleep(Duration::from_secs(seconds.unsigned_abs() + 2)).await;
    seconds
}

async fn change(client: &Client) -> Failed {
    let sent = client.send(ALEX, Method::PUT, &REPO, &json!({})).await;
    sent.expect_err("should fail")
}

#[tokio::test(start_paused = true)]
async fn a_limit_that_a_change_met_stops_everything() {
    let (fake, client) = repo(vec![pay()]).await;
    let busy = Reply::says(429, "Slow down.").header("Retry-After", "600");
    fake.on("PUT", API, PAY, busy);

    let error = change(&client).await;

    assert!(is_about(pause(&error), 600), "{error:?}");
    for client in [&client, &client.for_user()] {
        let error = read(client).await.expect_err("should wait");
        assert!(is_about(pause(&error), 600), "{error:?}");
    }
    assert_eq!(asked(&fake).len(), 1);
}

/// Something in between can say this after it has passed the change on.
#[tokio::test(start_paused = true)]
async fn a_busy_server_leaves_a_change_open_and_gets_its_pause() {
    let (fake, client) = repo(vec![pay()]).await;
    let busy = Reply::text(503, "").header("Retry-After", "600");
    fake.on("PUT", API, PAY, busy);

    let error = change(&client).await;

    assert!(matches!(error, Failed::NoAnswer(_)), "{error:?}");
    let error = read(&client).await.expect_err("should wait");
    assert!(is_about(pause(&error), 600), "{error:?}");
    assert_eq!(asked(&fake).len(), 1);
}

/// Our clock is twenty minutes late.
#[tokio::test(start_paused = true)]
async fn the_clock_of_github_counts() {
    let theirs = Timestamp::now() + SignedDuration::from_mins(20);
    let reset = theirs.as_second() + 600;
    let empty = Reply::says(403, "API rate limit exceeded")
        .header(
            "Date",
            &theirs.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string(),
        )
        .header("X-RateLimit-Remaining", "0")
        .header("X-RateLimit-Reset", &reset.to_string());
    let (_fake, client) = repo(vec![empty]).await;

    let error = read(&client).await.expect_err("should fail");

    assert!(is_about(pause(&error), 600), "{error:?}");
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_searches_is_not_the_one_of_all_others() {
    let (_fake, client) = repo(vec![pay().left("search", 0, 600), pay()]).await;

    for _ in 0..2 {
        assert_eq!(read(&client).await.expect("a repo").name, "pay");
    }
}

/// Also if the good answer says that nothing changed.
#[tokio::test(start_paused = true)]
async fn after_a_good_answer_the_pauses_are_short_again() {
    let etag = |reply: Reply| reply.header("ETag", "\"x\"");
    for good in [etag(pay()), Reply::text(304, "")] {
        let replies = vec![etag(pay()), limit(), good, limit()];
        let (_fake, client) = repo(replies).await;
        assert!(read(&client).await.is_ok());

        let first = pause_of(&client).await;
        assert!(read(&client).await.is_ok());
        let second = pause_of(&client).await;

        assert!(is_about(first, 60) && is_about(second, 60), "{second}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_good_answer_of_rest_says_nothing_about_graphql() {
    let (fake, client) = start(alex().query("Who", limit())).await;
    fake.on("GET", API, PAY, pay());

    for expected in [60, 120, 240] {
        let answer = client.ask::<Named>(QUERY, json!({})).await;
        let seconds = pause(&answer.expect_err("should be a limit"));
        assert!(is_about(seconds, expected), "{seconds} for {expected}");
        sleep(Duration::from_secs(seconds.unsigned_abs() + 2)).await;
        assert!(read(&client).await.is_ok());
    }
}
