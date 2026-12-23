//! Which address a token works with, and who it belongs to.

use super::*;
use crate::domain::Person;
use crate::jira::fake::API;
use crate::jira::login::connect_over;
use crate::ports::LoginProblem;

const MYSELF: &str = "/rest/api/3/myself";
const CLOUD_MYSELF: &str = "/ex/jira/1f2e-3d4c/rest/api/3/myself";
const TENANT: &str = "/_edge/tenant_info";

fn alex() -> Reply {
    let body = json!({"accountId": "a-1", "displayName": "Alex\u{1b}", "active": true});
    Reply::json(200, &body)
}

fn rejected() -> Reply {
    Reply::text(401, "").header(REASON, "AUTHENTICATED_FAILED")
}

fn tenant() -> Reply {
    Reply::json(200, &json!({"cloudId": "1f2e-3d4c"}))
}

async fn connect(fake: &Fake) -> Result<(Client, Person), PortError> {
    connect_over(Web::to_fake(fake), SITE, EMAIL, &Secret::new(TOKEN)).await
}

async fn connect_error(fake: &Fake) -> PortError {
    connect(fake).await.err().expect("should fail")
}

/// Host and path of all requests, with a mark for those with the login.
fn asked(fake: &Fake) -> Vec<String> {
    let show = |seen: &super::super::fake::Seen| {
        let login = seen.headers.get("authorization").map(|login| {
            assert_eq!(login, LOGIN);
            " with login"
        });
        let host = seen.url.host_str().expect("host");
        format!("{host}{}{}", seen.url.path(), login.unwrap_or_default())
    };
    fake.seen().iter().map(show).collect()
}

#[tokio::test(start_paused = true)]
async fn a_token_without_scopes_uses_the_site() {
    let fake = Fake::start();
    fake.on("GET", SITE, MYSELF, alex());
    fake.on("GET", SITE, STORY, named("Alex"));

    let (client, me) = connect(&fake).await.unwrap_or_else(|e| panic!("{e}"));

    let expected = Person {
        id: "a-1".into(),
        name: "Alex".into(),
    };
    assert_eq!(me, expected);
    client.get::<Named>(STORY, &[]).await.expect("should read");
    assert_eq!(asked(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_scoped_token_finds_its_address() {
    let fake = Fake::start();
    fake.on("GET", SITE, MYSELF, rejected());
    fake.on("GET", SITE, TENANT, tenant());
    fake.on("GET", API, CLOUD_MYSELF, alex());
    let story = format!("/ex/jira/1f2e-3d4c{STORY}");
    fake.on("GET", API, &story, named("Alex"));

    let (client, me) = connect(&fake).await.unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(me.id, "a-1");
    client.get::<Named>(STORY, &[]).await.expect("should read");
    assert_eq!(
        asked(&fake),
        [
            format!("{SITE}{MYSELF} with login"),
            format!("{SITE}{TENANT}"),
            format!("{API}{CLOUD_MYSELF} with login"),
            format!("{API}{story} with login"),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_wrong_token_is_rejected_at_both_addresses() {
    let fake = Fake::start();
    fake.on("GET", SITE, MYSELF, rejected());
    fake.on("GET", SITE, TENANT, tenant());
    fake.on("GET", API, CLOUD_MYSELF, Reply::text(401, ""));

    let error = connect_error(&fake).await;

    assert_eq!(error, PortError::Login(LoginProblem::Rejected));
    assert_eq!(fake.seen().len(), 3, "more tries could lock the account");
}

#[tokio::test(start_paused = true)]
async fn a_blocked_login_is_not_tried_elsewhere() {
    let fake = Fake::start();
    let blocked = Reply::text(401, "").header(REASON, "AUTHENTICATION_DENIED");
    fake.on("GET", SITE, MYSELF, blocked);

    let error = connect_error(&fake).await;

    assert_eq!(error, PortError::Login(LoginProblem::Blocked));
    assert_eq!(fake.seen().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_cloud_id_cannot_change_the_address() {
    for reply in [
        Reply::json(200, &json!({"cloudId": "../../x"})),
        Reply::json(200, &json!({"cloudId": ""})),
        Reply::text(404, ""),
    ] {
        let fake = Fake::start();
        fake.on("GET", SITE, MYSELF, rejected());
        fake.on("GET", SITE, TENANT, reply);

        let error = connect_error(&fake).await;

        assert_eq!(error, PortError::Login(LoginProblem::Rejected));
        assert_eq!(fake.seen().len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_does_not_blame_the_token() {
    let fake = Fake::start();
    fake.on("GET", SITE, MYSELF, rejected());
    fake.on("GET", SITE, TENANT, tenant().lost());

    let error = connect_error(&fake).await;

    let text = "The connection to Jira broke. Try again.";
    assert_eq!(error, PortError::NoAnswer(text.into()));
}

#[tokio::test(start_paused = true)]
async fn trouble_at_jira_does_not_blame_the_token() {
    let after = |reply: Reply| async {
        let fake = Fake::start();
        fake.on("GET", SITE, MYSELF, rejected());
        fake.on("GET", SITE, TENANT, reply);
        connect_error(&fake).await
    };

    for reply in [
        Reply::text(429, ""),
        Reply::text(503, "").header("Retry-After", "5"),
    ] {
        let error = after(reply).await;
        assert!(matches!(error, PortError::Busy { .. }), "{error:?}");
    }
    let text = "Jira has a problem (error 502). Try again later.";
    let error = after(Reply::text(502, "")).await;
    assert_eq!(error, PortError::NoAnswer(text.into()));
}

#[tokio::test(start_paused = true)]
async fn a_site_without_jira_is_named() {
    let fake = Fake::start();
    fake.on("GET", SITE, MYSELF, Reply::text(404, "<html></html>"));

    let error = connect_error(&fake).await;

    let text = "There is no Jira at this address. Check the site in your settings.";
    assert_eq!(error, PortError::Refused(text.into()));
}

#[tokio::test]
async fn a_wrong_site_is_refused_before_anything_is_sent() {
    for site in ["alex@example.com", "jira.example.com", "a.b.atlassian.net"] {
        let fake = Fake::start();
        let web = Web::to_fake(&fake);
        let result = connect_over(web, site, EMAIL, &Secret::new(TOKEN)).await;

        let error = result.err().expect("should fail").to_string();
        assert!(error.contains("isn't valid"), "{error}");
        assert!(fake.seen().is_empty(), "{site}");
    }
}
