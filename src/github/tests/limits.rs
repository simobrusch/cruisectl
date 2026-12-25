//! What a refusal means, and whom it stops.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::sleep;

use super::*;
use crate::github::budget::{Api, Pace};

const RIGHTS: &str = "X-Accepted-GitHub-Permissions";
const LACKS: &str = "Resource not accessible by personal access token";
pub(super) const SECONDARY: &str = "You have exceeded a secondary rate limit.";

async fn refused(reply: Reply) -> Failed {
    let (fake, client) = repo(vec![reply]).await;
    let error = read(&client).await.expect_err("should fail");
    assert_eq!(asked(&fake).len(), 1, "it asks once");
    error
}

/// For how many seconds GitHub wants no requests.
pub(super) fn pause(error: &Failed) -> i64 {
    let Failed::Limit { until } = error else {
        panic!("should be a limit: {error:?}");
    };
    until.duration_since(Timestamp::now()).as_secs()
}

pub(super) fn is_about(seconds: i64, expected: i64) -> bool {
    (expected - 3..=expected + 3).contains(&seconds)
}

#[tokio::test(start_paused = true)]
async fn a_limit_is_no_missing_right() {
    let limit = Reply::says(403, "API rate limit exceeded")
        .header(RIGHTS, "contents=read")
        .left("core", 0, 1200);
    let (fake, client) = repo(vec![limit, pay()]).await;

    let first = pause(&read(&client).await.expect_err("should fail"));
    let second = pause(&read(&client).await.expect_err("should fail"));

    assert!(is_about(first, 1200) && is_about(second, 1200));
    assert_eq!(asked(&fake).len(), 1, "nobody asks during a pause");
}

#[tokio::test(start_paused = true)]
async fn sso_comes_before_a_limit_and_a_missing_right() {
    let link = "https://github.com/orgs/shop/sso?authorization_request=x";
    let sso = |url: &str| {
        Reply::says(403, "Resource protected by organization SAML enforcement.")
            .header("X-GitHub-SSO", &format!("required; url={url}"))
            .header(RIGHTS, "contents=read")
            .left("core", 0, 1200)
    };

    let link = Some(link.to_string());
    let good = refused(sso(link.as_deref().unwrap_or_default())).await;
    assert_eq!(good, Failed::Sso { link });
    for odd in [
        "https://github.com.example.net/x",
        "http://github.com/x",
        "https://github.com:8443/x",
        "https://someone@github.com/x",
        "https://:x@github.com/x",
        "x",
    ] {
        assert_eq!(refused(sso(odd)).await, Failed::Sso { link: None }, "{odd}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_missing_right_is_named() {
    let needs = |needs: &str| Failed::MissingRight {
        needs: needs.into(),
    };
    let fine = |rights: &str| Reply::says(403, LACKS).header(RIGHTS, rights);
    let classic = |has: &str| {
        Reply::says(403, "No.")
            .header("X-OAuth-Scopes", has)
            .header("X-Accepted-OAuth-Scopes", "public_repo, repo")
    };

    let one = refused(fine("contents=read")).await;
    assert_eq!(one, needs(&format!("{LACKS} (needs contents: read)")));
    let several = refused(fine("pull_requests=write,contents=read; issues=write")).await;
    let text = "pull requests: write and contents: read, or issues: write";
    assert_eq!(several, needs(&format!("{LACKS} (needs {text})")));
    assert_eq!(
        refused(classic("gist")).await,
        needs("No. (needs the scope public_repo or repo)")
    );
    // Here the token may do it, but not the person.
    assert_eq!(refused(classic("gist, repo")).await, needs("No."));
    assert_eq!(refused(Reply::says(403, LACKS)).await, needs(LACKS));
    let silent = Reply::text(403, "").header(RIGHTS, "contents=read");
    assert_eq!(refused(silent).await, needs("contents: read"));
}

#[tokio::test(start_paused = true)]
async fn a_problem_of_one_repo_stops_nothing_else() {
    let sso = Reply::says(403, "No.").header("X-GitHub-SSO", "required");
    for reply in [sso, Reply::says(403, LACKS), Reply::says(404, "Not Found")] {
        let (_fake, client) = repo(vec![reply, pay()]).await;

        assert!(read(&client).await.is_err());

        assert_eq!(read(&client).await.expect("a repo").name, "pay");
    }
}

#[tokio::test(start_paused = true)]
async fn too_many_wrong_logins_stop_everything() {
    let text = "Maximum number of login attempts exceeded. Please try again later.";
    let (fake, client) = repo(vec![Reply::says(403, text), pay()]).await;

    for _ in 0..2 {
        let error = read(&client).await.expect_err("should fail");
        assert!(matches!(error, Failed::Login(_)), "{error:?}");
    }

    assert_eq!(asked(&fake).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_limit_without_a_time_is_waited_for_longer_each_time() {
    let (fake, client) = repo(vec![Reply::says(403, SECONDARY)]).await;

    for (seconds, requests) in [(60, 1), (120, 2), (240, 3)] {
        let left = pause(&read(&client).await.expect_err("should fail"));
        assert!(is_about(left, seconds), "{left} for {seconds}");
        assert_eq!(asked(&fake).len(), requests);
        sleep(Duration::from_secs(seconds.unsigned_abs() + 2)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn no_pause_is_longer_than_an_hour() {
    let asked = Reply::says(429, SECONDARY).header("Retry-After", "7200");
    let reset = Reply::says(403, SECONDARY).left("core", 0, 7200);

    for limit in [asked, reset] {
        let left = pause(&refused(limit).await);
        assert!(is_about(left, 3600), "{left}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_short_pause_is_waited_for() {
    let short = Reply::says(403, SECONDARY).header("Retry-After", "2");
    for busy in [short, Reply::text(503, "")] {
        let (fake, client) = repo(vec![busy, pay()]).await;

        assert_eq!(read(&client).await.expect("a repo").name, "pay");

        assert_eq!(asked(&fake).len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_budget_of_graphql_leaves_rest_alone() {
    let limit = Reply::graph(&json!(null), &[("RATE_LIMITED", "viewer")]).left("graphql", 0, 900);
    let (fake, client) = start(alex().query("Who", limit)).await;
    fake.on("GET", API, PAY, pay());

    for _ in 0..2 {
        let error = client.ask::<Named>("query Who { viewer }", json!({})).await;
        let left = pause(&error.expect_err("should fail"));
        assert!(is_about(left, 900), "{left}");
    }

    assert_eq!(read(&client).await.expect("a repo").name, "pay");
    assert_eq!(asked(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_last_allowed_request_still_has_an_answer() {
    let (fake, client) = repo(vec![pay().left("core", 0, 600), pay()]).await;

    assert!(read(&client).await.is_ok());

    assert!(is_about(
        pause(&read(&client).await.expect_err("too much")),
        600
    ));
    sleep(Duration::from_secs(602)).await;
    assert!(read(&client).await.is_ok());
    assert_eq!(asked(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_pace_depends_on_what_is_left_at_this_point_of_the_hour() {
    for (remaining, seconds, pace) in [
        (4900, 3600, Pace::Normal),
        (2400, 3600, Pace::Slow),
        // Half of the hour is over, so half of it may be gone.
        (2400, 1800, Pace::Normal),
        (1200, 1800, Pace::Slow),
        (400, 3600, Pace::OnlyUser),
        (400, 60, Pace::OnlyUser),
    ] {
        let (_fake, client) = repo(vec![pay().left("core", remaining, seconds)]).await;

        assert_eq!(client.pace(Api::Rest), Pace::Normal, "nobody knows yet");
        read(&client).await.expect("a repo");

        assert_eq!(client.pace(Api::Rest), pace, "{remaining} for {seconds}");
        assert_eq!(client.pace(Api::GraphQl), Pace::Normal);
    }
}

/// GitHub's regions count for themselves, so the number goes up and down.
#[tokio::test(start_paused = true)]
async fn the_smallest_number_of_an_hour_counts() {
    let replies = [300, 4000].map(|left| pay().left("core", left, 1800));
    let next_hour = pay().left("core", 4990, 1800 + 3600);
    let (_fake, client) = repo([&replies[..], &[next_hour]].concat()).await;

    for pace in [Pace::OnlyUser, Pace::OnlyUser, Pace::Normal] {
        read(&client).await.expect("a repo");
        assert_eq!(client.pace(Api::Rest), pace);
    }
}
