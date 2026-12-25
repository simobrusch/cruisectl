use serde_json::{Value, json};

use super::*;
use crate::github::client::Client;
use crate::github::fake::deployments::{PENDING, run, team, user, waiting};
use crate::github::fake::{API, Data, Fake, Reply};
use crate::github::tests::start;

async fn github(run: Value, pending: &[Value]) -> (Fake, Client) {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    start(data.waits(run, pending)).await
}

async fn look(client: &Client) -> Result<Deployments, Failed> {
    read(&Reader::new(client.for_user()), "shop/pay", 9).await
}

async fn known(run: Value, pending: &[Value]) -> Deployments {
    let (_fake, client) = github(run, pending).await;
    look(&client).await.expect("an answer")
}

fn with(mut value: Value, name: &str, now: impl Into<Value>) -> Value {
    value[name] = now.into();
    value
}

#[tokio::test(start_paused = true)]
async fn all_that_a_run_waits_for_is_shown() {
    let production = waiting(5, "production", true, &[user("alex"), team("Back end")]);
    let europe = waiting(6, "europe", false, &[]);
    let europe = with(europe, "wait_timer", 30);

    let known = known(run(), &[production, europe]).await;

    let expected = Deployments {
        attempt: 2,
        head: Sha("a1b2c3d4e5".into()),
        title: "Add card form".into(),
        started_by: Some("lena".into()),
        is_mine: false,
        waiting: vec![
            Deployment {
                environment: 5,
                name: "production".into(),
                may_approve: Some(true),
                reviewers: vec!["alex".into(), "the team Back end".into()],
                wait_minutes: 0,
            },
            Deployment {
                environment: 6,
                name: "europe".into(),
                may_approve: Some(false),
                reviewers: Vec::new(),
                wait_minutes: 30,
            },
        ],
    };
    assert_eq!(known, expected);
}

/// GitHub bars whoever started the last attempt, not the first one.
#[tokio::test(start_paused = true)]
async fn the_last_attempt_says_whose_run_it_is() {
    let by = |id, login| json!({"id": id, "login": login});
    for (last, first, expected, is_mine) in [
        (by(101, "alex"), by(102, "lena"), Some("alex"), true),
        (by(102, "lena"), by(101, "alex"), Some("lena"), false),
        (Value::Null, by(101, "alex"), None, false),
    ] {
        let run = with(with(run(), "triggering_actor", last), "actor", first);
        let known = known(run, &[]).await;
        assert_eq!(known.started_by.as_deref(), expected);
        assert_eq!(known.is_mine, is_mine);
    }
}

/// Without any reviewer it would look as if only a timer was in the way.
#[tokio::test(start_paused = true)]
async fn a_reviewer_without_a_name_still_counts() {
    let gone = json!({"type": "Team", "reviewer": null});
    let known = known(run(), &[waiting(5, "production", false, &[gone])]).await;

    assert_eq!(known.waiting[0].reviewers, ["somebody without a name"]);
}

#[tokio::test(start_paused = true)]
async fn a_right_that_github_does_not_name_is_unknown() {
    let odd = with(
        waiting(5, "production", true, &[user("alex")]),
        "current_user_can_approve",
        Value::Null,
    );
    assert_eq!(known(run(), &[odd]).await.waiting[0].may_approve, None);
}

#[tokio::test(start_paused = true)]
async fn names_and_texts_are_safe_to_show() {
    let odd = "pro\u{202e}duction\u{1b}[2J";
    let run = with(
        run(),
        "head_commit",
        json!({"message": "\u{1b}]0;x\u{7}Fix\r\nMore"}),
    );
    let run = with(
        run,
        "triggering_actor",
        json!({"id": 102, "login": "le\u{1b}[31mna"}),
    );

    let known = known(run, &[waiting(5, odd, true, &[user(odd), team(odd)])]).await;

    let texts = format!("{known:?}");
    assert!(!texts.contains("\\u{"), "{texts}");
    assert_eq!(known.title, "Fix");
    assert_eq!(known.started_by.as_deref(), Some("lena"));
}

#[tokio::test(start_paused = true)]
async fn a_commit_without_a_message_has_no_title() {
    let known = known(with(run(), "head_commit", Value::Null), &[]).await;
    assert_eq!(known.title, "");
}

/// What is missing could be the one that matters.
#[tokio::test(start_paused = true)]
async fn a_list_that_lacks_some_is_none() {
    let page = Reply::json(200, &json!([waiting(5, "test", true, &[user("alex")])]));
    let sso = "partial-results; organizations=1";
    let next = "<https://api.github.com/next>; rel=\"next\"";
    for reply in [
        page.clone().header("X-GitHub-SSO", sso),
        page.header("Link", next),
        Reply::json(200, &json!([{"environment": {"id": 5, "name": "test"}}])),
        Reply::text(200, "<html>"),
    ] {
        let (fake, client) = github(run(), &[]).await;
        fake.on("GET", API, PENDING, reply);
        let read = look(&client).await;
        assert!(matches!(read, Err(Failed::Unreadable(_))), "{read:?}");
    }
}

/// An attempt that began in between must not get what the old one waited for with its
/// own number, so the run is read last.
#[tokio::test(start_paused = true)]
async fn the_attempt_is_read_after_what_waits() {
    let (fake, client) = github(run(), &[]).await;
    look(&client).await.expect("an answer");

    let seen = fake.seen();
    let paths: Vec<_> = seen.iter().map(|seen| seen.url.path()).collect();
    let list = paths.iter().position(|path| *path == PENDING);
    let run = paths.iter().rposition(|path| path.ends_with("/runs/9"));
    assert!(list.is_some() && list < run, "{paths:?}");
}
