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
        Reply::error(429, "Slow down."),
    ] {
        let error = write_error(reply).await;

        assert!(matches!(error, PortError::Busy { .. }), "{error:?}");
    }
    let error = write_error(Reply::error(409, "Someone else was faster.")).await;
    assert_eq!(error, PortError::Refused("Someone else was faster.".into()));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_unknown() {
    // Whoever asked for the change says that it's unknown whether it was made.
    let lost = PortError::NoAnswer("Jira's answer got lost.".into());
    let done = || Reply::json(200, &json!({"id": "1"}));

    for reply in [
        done().lost(),
        done().cut(),
        done().after(Duration::from_secs(60)),
        Reply::text(200, vec![b' '; 33 * 1024 * 1024]),
        Reply::text(200, "<html>Log in to the Wi-Fi</html>"),
    ] {
        assert_eq!(write_error(reply).await, lost);
    }
}

#[tokio::test(start_paused = true)]
async fn after_trouble_at_jira_a_change_is_unknown() {
    for status in [500, 502, 503, 504] {
        let error = write_error(Reply::text(status, "")).await;

        let text = format!("Jira has a problem (error {status}).");
        assert_eq!(error, PortError::NoAnswer(text));
    }
}

/// Something in between can ask for a pause after it has passed the change on.
#[tokio::test(start_paused = true)]
async fn a_busy_server_leaves_a_change_open_and_gets_its_pause() {
    let fake = Fake::start();
    let busy = Reply::text(503, "").header("Retry-After", "90");
    fake.on("PUT", SITE, STORY, busy);
    let client = client(&fake);

    let error = client.send(Method::PUT, STORY, &json!({})).await;

    let text = "Jira has a problem (error 503).";
    assert_eq!(error.err(), Some(PortError::NoAnswer(text.into())));
    let read = client.get::<Named>(STORY, &[]).await;
    assert!(matches!(read, Err(PortError::Busy { .. })), "{read:?}");
    assert_eq!(fake.seen().len(), 1);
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
