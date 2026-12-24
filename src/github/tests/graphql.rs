//! Questions that can be answered in part.

use std::time::Duration;

use super::*;

const QUERY: &str = "query Prs($first: Int!) { repository { name state } }";

#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    repository: Option<Repository>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Repository {
    name: String,
    state: Option<String>,
}

fn state(state: Option<&str>) -> serde_json::Value {
    json!({"repository": {"name": "pay", "state": state}})
}

fn firsts(fake: &Fake) -> Vec<serde_json::Value> {
    let first = |seen: &Seen| seen.json()["variables"]["first"].clone();
    asked(fake).iter().map(first).collect()
}

/// As GitHub does it when a question takes more than ten seconds.
fn gives_up(status: u16) -> Reply {
    Reply::text(status, "<html>").after(Duration::from_secs(10))
}

#[tokio::test(start_paused = true)]
async fn partial_data_keeps_its_errors() {
    let reply = Reply::graph(&state(None), &[("FORBIDDEN", "repository.state")]);
    let (_fake, client) = start(alex().query("Prs", reply)).await;

    let answer = client.ask::<Answer>(QUERY, json!({"first": 10})).await;

    let (answer, missing) = answer.expect("a part").split();
    let repository = answer.repository.expect("a repo");
    assert_eq!((repository.name.as_str(), repository.state), ("pay", None));
    let needs = "Something is FORBIDDEN".into();
    let denied = Denied {
        path: "repository.state".into(),
        why: Failed::MissingRight { needs },
    };
    assert_eq!(missing, Some(Missing::Denied(vec![denied])));
}

#[tokio::test(start_paused = true)]
async fn an_answer_with_nothing_but_errors_is_a_failure() {
    #[derive(Debug, Deserialize)]
    #[expect(dead_code, reason = "it is only parsed")]
    struct Whole {
        repository: Repository,
    }
    let none = json!({"repository": null});
    for (data, kind) in [(json!(null), "NOT_FOUND"), (none, "NOT_FOUND")] {
        let reply = Reply::graph(&data, &[(kind, "repository")]);
        let (_fake, client) = start(alex().query("Prs", reply)).await;

        let answer = client.ask::<Whole>(QUERY, json!({})).await;

        assert_eq!(answer.expect_err("should fail"), Failed::NotFound);
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_that_takes_too_long_is_halved_once() {
    for status in [502, 504] {
        halves_once(status).await;
    }
}

async fn halves_once(status: u16) {
    let good = Reply::graph(&state(None), &[]);
    let data = alex().query("Prs", gives_up(status)).query("Prs", good);
    let (fake, client) = start(data).await;
    let answer = client.ask::<Answer>(QUERY, json!({"first": 10})).await;
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(firsts(&fake), [10, 5]);

    let (fake, client) = start(alex().query("Prs", gives_up(status))).await;
    let answer = client.ask::<Answer>(QUERY, json!({"first": 10})).await;
    assert!(matches!(answer, Err(Failed::NoAnswer(_))), "{answer:?}");
    assert_eq!(firsts(&fake), [10, 5]);

    // There is nothing to halve.
    let (fake, client) = start(alex().query("Prs", gives_up(status))).await;
    let answer = client.ask::<Answer>(QUERY, json!({"first": 1})).await;
    assert!(matches!(answer, Err(Failed::NoAnswer(_))), "{answer:?}");
    assert_eq!(firsts(&fake), [1]);
}

/// The first question only makes GitHub work it out.
#[tokio::test(start_paused = true)]
async fn an_unknown_state_can_be_clean_a_moment_later() {
    let [unknown, clean] = ["UNKNOWN", "CLEAN"].map(|x| Reply::graph(&state(Some(x)), &[]));
    let (_fake, client) = start(alex().query("Prs", unknown).query("Prs", clean)).await;

    for expected in ["UNKNOWN", "CLEAN"] {
        let answer = client.ask::<Answer>(QUERY, json!({})).await;
        let repository = whole(answer.expect("an answer")).repository;
        let state = repository.expect("a repo").state;
        assert_eq!(state.as_deref(), Some(expected));
    }
}

/// Questions are sent again, which a change must never be.
#[tokio::test(start_paused = true)]
async fn a_change_is_no_question() {
    let (fake, client) = start(alex()).await;

    for change in [
        "mutation X { x }",
        " mutation{ x }",
        "# x\nmutation X { x }",
    ] {
        let answer = client.ask::<Answer>(change, json!({})).await;
        assert!(matches!(answer, Err(Failed::Refused(_))), "{answer:?}");
    }

    assert!(asked(&fake).is_empty());
}
