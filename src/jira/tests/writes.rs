//! Changes are sent once, whatever happens.

use std::time::Duration;

use super::*;

/// The error, after making sure that nothing was sent twice.
async fn write_error(reply: Reply) -> PortError {
    let (result, fake) = write(vec![reply, Reply::text(204, "")]).await;
    assert_eq!(fake.seen().len(), 1, "it sends once");
    result.expect_err("should fail")
}

#[tokio::test(start_paused = true)]
async fn a_change_is_sent_as_json() {
    let (result, fake) = write(vec![Reply::json(201, &json!({"id": "1"}))]).await;

    let answer = result.expect("should write");
    assert_eq!(
        (answer.status, answer.body),
        (201, Some(json!({"id": "1"})))
    );
    let seen = &fake.seen()[0];
    assert_eq!(seen.headers["content-type"], "application/json");
    assert_eq!(seen.headers["authorization"], LOGIN);
    assert_eq!(seen.body, br#"{"name":"Alex"}"#);
}

#[tokio::test(start_paused = true)]
async fn an_answer_can_be_empty_or_mixed() {
    let (empty, _fake) = write(vec![Reply::text(204, "")]).await;
    let mixed = json!({"entries": [{"issueId": 1, "status": 200}]});
    let (partly, _fake) = write(vec![Reply::json(207, &mixed)]).await;

    let empty = empty.expect("should write");
    assert_eq!((empty.status, empty.body), (204, None));
    let partly = partly.expect("should write");
    assert_eq!((partly.status, partly.body), (207, Some(mixed)));
}

#[tokio::test(start_paused = true)]
async fn a_write_is_sent_once() {
    for reply in [
        Reply::error(429, "Slow down.").header("Retry-After", "1"),
        Reply::error(503, "Slow down.").header("Retry-After", "1"),
        Reply::error(429, "Slow down."),
        Reply::error(503, "Slow down.").header("Retry-After", "Wed, 21 Oct 2015 07:28:00 GMT"),
    ] {
        let error = write_error(reply).await;

        assert!(matches!(error, PortError::Busy { .. }), "{error:?}");
    }
    let error = write_error(Reply::error(409, "Someone else was faster.")).await;
    assert_eq!(error, PortError::Refused("Someone else was faster.".into()));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_unknown() {
    let unknown = "Jira's answer got lost. It's unknown whether the change was made.";
    let done = || Reply::json(200, &json!({"id": "1"}));

    for reply in [
        done().lost(),
        done().cut(),
        done().after(Duration::from_secs(60)),
        Reply::text(200, vec![b' '; 33 * 1024 * 1024]),
        Reply::text(200, "<html>Log in to the Wi-Fi</html>"),
    ] {
        assert_eq!(write_error(reply).await, PortError::Other(unknown.into()));
    }
}

#[tokio::test(start_paused = true)]
async fn after_trouble_at_jira_a_change_is_unknown() {
    for status in [500, 502, 503, 504] {
        let error = write_error(Reply::text(status, "")).await;

        let text = format!(
            "Jira has a problem (error {status}). It's unknown whether the change was made."
        );
        assert_eq!(error, PortError::Other(text));
    }
}

/// For a story it's a matter of permission, not of the license.
#[tokio::test(start_paused = true)]
async fn a_change_without_permission_is_refused() {
    let fake = Fake::start();
    fake.on("PUT", SITE, BOARD, Reply::text(403, ""));

    let result = client(&fake).send(Method::PUT, BOARD, &json!({})).await;

    let text = "You don't have permission for this in Jira. Ask an administrator.";
    assert_eq!(result.err(), Some(PortError::Refused(text.into())));
}
