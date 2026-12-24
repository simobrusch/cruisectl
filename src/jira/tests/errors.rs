//! What each answer of Jira means for the user.

use super::*;
use crate::http::fake::log_of;
use crate::jira::refused as login_refused;
use crate::ports::LoginProblem;

fn refused(text: &str) -> PortError {
    PortError::Refused(text.into())
}

fn no_answer(text: &str) -> PortError {
    PortError::NoAnswer(text.into())
}

fn other(text: &str) -> PortError {
    PortError::Other(text.into())
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_read() {
    let (result, fake) = read(STORY, vec![named("Alex")]).await;

    assert_eq!(result.expect("should read").name, "Alex");
    let seen = &fake.seen()[0];
    assert_eq!(seen.headers["authorization"], LOGIN);
    assert_eq!(seen.headers["accept"], "application/json");
}

#[tokio::test(start_paused = true)]
async fn a_wrong_or_expired_token_is_a_rejected_login() {
    let error = read_error(STORY, Reply::text(401, "Unauthorized")).await;

    assert_eq!(error, login_refused(LoginProblem::Rejected));
}

#[tokio::test(start_paused = true)]
async fn a_missing_story_can_be_a_rejected_login() {
    let missing = Reply::error(404, "Issue does not exist or you do not have permission.");
    let reply = missing.header(REASON, "AUTHENTICATED_FAILED");

    let error = read_error(STORY, reply).await;

    assert_eq!(error, login_refused(LoginProblem::Rejected));
}

/// Jira may answer as if nobody was logged in, with less data.
#[tokio::test(start_paused = true)]
async fn an_answer_for_strangers_is_a_rejected_login() {
    let error = read_error(STORY, named("Alex").header(REASON, "AUTHENTICATED_FAILED")).await;

    assert_eq!(error, login_refused(LoginProblem::Rejected));
}

#[tokio::test(start_paused = true)]
async fn a_captcha_is_a_blocked_login() {
    for status in [401, 403] {
        let reply = Reply::text(status, "").header(REASON, "AUTHENTICATION_DENIED");

        let error = read_error(STORY, reply).await;

        assert_eq!(error, login_refused(LoginProblem::Blocked), "{status}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_missing_scope_is_named() {
    let body = json!({"code": 401, "message": "Unauthorized; scope does not match"});

    let error = read_error(STORY, Reply::json(401, &body)).await;

    assert_eq!(error, login_refused(LoginProblem::MissingScope));
}

#[tokio::test(start_paused = true)]
async fn a_closed_board_means_no_license() {
    let error = read_error(BOARD, Reply::error(403, "Forbidden")).await;

    assert_eq!(error, login_refused(LoginProblem::NoLicense));
}

#[tokio::test(start_paused = true)]
async fn a_refusal_has_the_words_of_jira() {
    let body = json!({
        "errorMessages": ["You can't do\nthat.\u{1b}[2J"],
        "errors": {"resolution": "Pick one."},
    });

    for status in [400, 403, 404, 409, 422] {
        let error = read_error(STORY, Reply::json(status, &body)).await;

        let text = "You can't do that.[2J resolution: Pick one.";
        assert_eq!(error, refused(text), "{status}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_without_words_gets_ours() {
    for (status, text) in [
        (
            403,
            "You don't have permission for this in Jira. Ask an administrator.",
        ),
        (
            404,
            "Jira can't find this. It may be deleted, or you may not see it.",
        ),
        (400, "Jira refused this (error 400)."),
        (413, "This is too large for Jira."),
    ] {
        let error = read_error(STORY, Reply::text(status, "<html>No</html>")).await;

        assert_eq!(error, refused(text), "{status}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_text_is_cut() {
    let error = read_error(STORY, Reply::error(400, &"ä".repeat(5_000))).await;

    assert_eq!(error, refused(&format!("{}…", "ä".repeat(299))));
}

#[tokio::test(start_paused = true)]
async fn a_removed_address_asks_for_an_update() {
    let error = read_error(STORY, Reply::text(410, "")).await;

    assert_eq!(
        error,
        refused("Jira no longer offers this. Look for a newer version of cruisectl.")
    );
}

#[tokio::test(start_paused = true)]
async fn trouble_at_jira_is_said() {
    for status in [500, 502, 504] {
        let error = read_error(STORY, Reply::text(status, "<html>Error</html>")).await;

        let text = format!("Jira has a problem (error {status}). Try again later.");
        assert_eq!(error, no_answer(&text));
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_no_json_is_not_shown() {
    let error = read_error(STORY, Reply::text(200, "<html>Log in to the Wi-Fi</html>")).await;

    assert_eq!(
        error,
        other("Jira's answer couldn't be read. Something else may have answered, such as a proxy.")
    );
}

#[tokio::test(start_paused = true)]
async fn no_connection_means_offline() {
    let fake = Fake::start();
    fake.disappear();

    let result = client(&fake).get::<Named>(STORY, &[]).await;
    let written = client(&fake).send(Method::PUT, STORY, &json!({})).await;

    assert_eq!(result, Err(PortError::Offline));
    assert_eq!(written.err(), Some(PortError::Offline));
}

#[tokio::test(start_paused = true)]
async fn a_broken_connection_is_said() {
    let text = "The connection to Jira broke. Try again.";

    for reply in [named("Alex").lost(), named("Alex").cut()] {
        assert_eq!(read_error(STORY, reply).await, no_answer(text));
    }
}

#[tokio::test(start_paused = true)]
async fn an_old_address_is_logged_once() {
    let fake = Fake::start();
    let old = || {
        named("Alex")
            .header("Deprecation", "@1798761600")
            .header("Sunset", "Sat, 30 Jan 2027 00:00:00 GMT")
    };
    fake.on("GET", SITE, "/rest/agile/1.0/board/7", old());
    fake.on("GET", SITE, "/rest/agile/1.0/board/8", old());
    fake.on("GET", SITE, STORY, Reply::text(410, ""));
    let client = client(&fake);

    let log = log_of(async {
        for path in ["/rest/agile/1.0/board/7", "/rest/agile/1.0/board/8"] {
            let result = client.get::<Named>(path, &[]).await;
            result.expect("should read");
        }
        for _ in 0..2 {
            let result = client.get::<Named>(STORY, &[]).await;
            result.expect_err("should fail");
        }
    })
    .await;

    let is_ours = |line: &&str| line.contains("cruisectl::jira");
    let lines: Vec<&str> = log.lines().filter(is_ours).collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines[0].contains("GET /rest/agile/1.0/board/*"), "{log}");
    assert!(lines[0].contains("30 Jan 2027"), "{log}");
    assert!(lines[1].contains("GET /rest/api/3/issue/*"), "{log}");
}
