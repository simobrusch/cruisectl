//! Where requests may go, how long they may take and how large answers may be.

use std::time::Duration;

use tokio::time::Instant;

use super::*;
use crate::jira::web::{self, address};

const MB: usize = 1024 * 1024;

#[tokio::test(start_paused = true)]
async fn a_redirect_never_gets_the_login() {
    let there = "http://elsewhere.example.com/";

    for status in [301, 302, 303, 307, 308] {
        let redirect = || Reply::text(status, "").header("Location", there);

        let (read, asked) = read(STORY, vec![redirect()]).await;
        let (written, sent) = write(vec![redirect()]).await;

        let text = "Jira moved to another address. Check the site in your settings.";
        let moved = PortError::Refused(text.into());
        assert_eq!(read, Err(moved.clone()), "{status}");
        assert_eq!(written.err(), Some(moved), "{status}");
        for fake in [asked, sent] {
            let seen = fake.seen();
            assert_eq!(seen.len(), 1, "{status}");
            assert_eq!(seen[0].url.host_str(), Some(SITE));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_huge_answer_is_refused() {
    let huge = || Reply::text(200, vec![b' '; 32 * MB + 1]);

    for reply in [huge(), huge().without_length()] {
        let error = read_error(STORY, reply).await;

        assert_eq!(
            error,
            PortError::Other("Jira's answer is too large (more than 32 MB).".into())
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_largest_answer_is_read() {
    let mut body = json!({"name": "Alex"}).to_string().into_bytes();
    body.resize(32 * MB, b' ');

    let (result, _fake) = read(STORY, vec![Reply::text(200, body).without_length()]).await;

    assert_eq!(result.expect("should read").name, "Alex");
}

/// Reading it without a limit would use up the stack and end the engine.
#[tokio::test(start_paused = true)]
async fn an_answer_that_is_nested_too_deep_is_an_error() {
    let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let fake = Fake::start();
    for depth in [100, 200, 1_000_000] {
        fake.on("GET", SITE, STORY, Reply::text(200, nested(depth)));
    }
    fake.on("GET", SITE, STORY, Reply::text(400, nested(1_000_000)));
    fake.on("POST", SITE, STORY, Reply::text(200, nested(1_000_000)));
    let client = client(&fake);
    let get = || client.get::<serde_json::Value>(STORY, &[]);

    assert!(get().await.is_ok());
    for _ in 0..2 {
        let error = get().await.expect_err("should fail").to_string();
        assert!(error.contains("couldn't be read"), "{error}");
    }
    let refused = PortError::Refused("Jira refused this (error 400).".into());
    assert_eq!(get().await, Err(refused));
    let written = client.send(Method::POST, STORY, &json!({})).await;
    let error = written.expect_err("should fail");
    assert!(matches!(error, PortError::NoAnswer(_)), "{error:?}");
}

#[tokio::test(start_paused = true)]
async fn a_slow_answer_is_given_up() {
    let start = Instant::now();

    let error = read_error(STORY, named("Alex").after(Duration::from_secs(60))).await;

    assert_eq!(
        error,
        PortError::NoAnswer("Jira didn't answer in time. Try again.".into())
    );
    assert_eq!(start.elapsed().as_secs(), 20);
}

#[tokio::test(start_paused = true)]
async fn at_most_four_requests_run_at_once() {
    let fake = Fake::start();
    let slow = named("Alex").after(Duration::from_secs(14));
    fake.on("GET", SITE, STORY, slow);
    let client = client(&fake);
    let get = || async { client.get::<Named>(STORY, &[]).await };

    // The wait for a turn doesn't count as part of the request, but it ends.
    let all = tokio::join!(
        get(),
        get(),
        get(),
        get(),
        get(),
        get(),
        get(),
        get(),
        get()
    );

    assert!(all.0.is_ok() && all.7.is_ok(), "{all:?}");
    assert!(matches!(all.8, Err(PortError::Busy { .. })), "{all:?}");
    assert_eq!(fake.seen().len(), 8);
    assert_eq!(fake.most_at_once(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_query_is_encoded() {
    let fake = Fake::start();
    fake.on("GET", SITE, STORY, named("Alex"));
    let query = [("jql", "project = PAY & x=1"), ("fields", "a,b")];

    let result = client(&fake).get::<Named>(STORY, &query).await;

    result.expect("should read");
    let url = &fake.seen()[0].url;
    let pairs: Vec<_> = url.query_pairs().into_owned().collect();
    let expected = query.map(|(name, value)| (name.to_string(), value.to_string()));
    assert_eq!(pairs, expected);
}

#[test]
fn no_path_leaves_its_base() {
    let base = "https://api.atlassian.com/ex/jira/1f-2e"
        .parse()
        .expect("url");

    for path in [
        "/../../../other",
        "/issue/../../../../me",
        "/issue/%2e%2e/x",
        "/issue\\..\\..",
        "/issue/..\\..\\other\\rest\\x",
        "/issue/..\\a\\b",
        "/issue/x\\..",
        "/issue/.",
        "/issue/%2E.",
        "/issue/.\t./x",
        "/issue//x",
        "/issue/",
        ".example.com/issue",
        "@example.com/issue",
        "",
    ] {
        let error = address(&base, path, &[]).expect_err(path).to_string();
        assert!(error.contains("nothing was sent"), "{error}");
    }

    let odd = address(&base, "/issue/PAY-1?x=1#y", &[]).expect("stays");
    assert_eq!(
        odd.as_str(),
        "https://api.atlassian.com/ex/jira/1f-2e/issue/PAY-1%3Fx=1%23y"
    );
}

#[test]
fn only_a_plain_https_site_is_used() {
    let web = Web::new().expect("should build");

    let site = web::site(&web, SITE).expect("a site");
    assert_eq!(site.as_str(), "https://example.atlassian.net/");
    let large = web::site(&web, "Example.Atlassian.NET").expect("a site");
    assert_eq!(large, site);
    for site in [
        "",
        "http://example.atlassian.net",
        "example.atlassian.net/x",
        "alex@example.com",
        "example.atlassian.net:8080",
        "example.atlassian.net?x",
        "example.atlassian.net#x",
        "exam ple.net",
        "127.0.0.1",
        "127.1",
        "[::1]",
        "example..net",
        "example.atlassian.net.",
        "zürich.example.com",
        "exam\tple.net",
        "example.atlassian.net\\x",
    ] {
        let error = web::site(&web, site).expect_err(site).to_string();
        assert!(error.contains("isn't valid"), "{error}");
    }
}

/// The engine has one thread for everything, so a large answer would hold it up.
#[tokio::test]
async fn a_very_large_answer_is_read_on_another_thread() {
    for (size, is_here) in [(1000, true), (1_100_000, false)] {
        let fake = Fake::start();
        fake.on("GET", SITE, STORY, named(&"x".repeat(size)));

        let turn = move |answer: serde_json::Value| {
            let name = answer["name"].as_str().map(str::len);
            Ok((name, std::thread::current().id()))
        };
        let read = client(&fake).read_as(STORY, &[], turn).await;

        let (name, thread) = read.expect("should read");
        assert_eq!(name, Some(size));
        assert_eq!(thread == std::thread::current().id(), is_here, "{size}");
    }
}
