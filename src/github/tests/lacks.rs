//! An answer that lacks something says so.

use super::*;
use crate::github::client::Fresh;

const RUNS: [&str; 5] = ["repos", "shop", "pay", "actions", "runs"];
const RUNS_PATH: &str = "/repos/shop/pay/actions/runs";

/// GitHub leaves out what an organization hides, and only says so in a header.
fn hides(reply: Reply) -> Reply {
    reply.header("X-GitHub-SSO", "partial-results; organizations=21955855")
}

fn goes_on(reply: Reply) -> Reply {
    let next = format!("<http://{API}{PAY}?page=2>; rel=\"next\"");
    reply.header("Link", &next)
}

fn gave_up() -> Reply {
    let body = json!({"incomplete_results": true, "name": "pay", "items": [{"name": "pay"}]});
    Reply::json(200, &body)
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_lacks_something_says_so_each_time() {
    for reply in [hides(pay()), goes_on(pay()), gave_up()] {
        let replies = vec![reply.header("ETag", "\"x\""), Reply::text(304, "")];
        let (_fake, client) = repo(replies).await;

        let first = client.get::<Named>(&REPO, &[]).await.expect("a repo");
        let second = client.get::<Named>(&REPO, &[]).await.expect("a repo");

        let part = Arc::new(Found::Part(Named { name: "pay".into() }, Missing::Items));
        assert_eq!(first, Fresh::New(part.clone()));
        assert_eq!(second, Fresh::Same(part));
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_that_lacks_something_says_so() {
    let whole = json!({"incomplete_results": false, "items": [{"name": "pay"}]});
    // These words only count in their place.
    let quoted = json!([{"name": "incomplete_results"}]);
    let list = Reply::json(200, &json!([{"name": "pay"}]));
    for (reply, is_whole) in [
        (hides(list), false),
        (gave_up_with_items(), false),
        (Reply::json(200, &whole), true),
        (Reply::json(200, &quoted), true),
    ] {
        let (fake, client) = start(alex()).await;
        fake.on("GET", API, RUNS_PATH, reply);

        let runs = client.pages::<Named>(&RUNS, &[], 100).await;

        let (runs, missing) = runs.expect("runs").split();
        assert_eq!((runs.len(), missing.is_none()), (1, is_whole));
    }
}

fn gave_up_with_items() -> Reply {
    let body = json!({"incomplete_results": true, "items": [{"name": "pay"}]});
    Reply::json(200, &body)
}

#[tokio::test(start_paused = true)]
async fn errors_in_an_unknown_form_are_not_overlooked() {
    let ask = async |errors: serde_json::Value| {
        let body = json!({"data": {"name": "pay"}, "errors": errors});
        let (_fake, client) = start(alex().query("Who", Reply::json(200, &body))).await;
        client.ask::<Named>("query Who { name }", json!({})).await
    };

    for odd in [json!({"message": "No."}), json!("No."), json!(true)] {
        let answer = ask(odd).await;
        assert!(matches!(answer, Err(Failed::Unreadable(_))), "{answer:?}");
    }
    for none in [json!(null), json!([])] {
        assert_eq!(whole(ask(none).await.expect("an answer")).name, "pay");
    }
}

#[tokio::test(start_paused = true)]
async fn a_question_that_lacks_an_organization_says_so() {
    let body = json!({"data": {"name": "pay"}});
    let reply = hides(Reply::json(200, &body));
    let (_fake, client) = start(alex().query("Who", reply)).await;

    let answer = client.ask::<Named>("query Who { name }", json!({})).await;

    assert_eq!(answer.expect("a part").split().1, Some(Missing::Items));
}

/// A list whose pages never end.
#[tokio::test(start_paused = true)]
async fn a_list_that_is_too_long_is_cut() {
    let (fake, client) = start(alex()).await;
    let page = goes_on(Reply::json(200, &json!([{"name": "pay"}])));
    fake.on("GET", API, PAY, page);

    let items = client.pages::<Named>(&REPO, &[], 100).await;

    let (items, missing) = items.expect("items").split();
    assert_eq!((items.len(), missing), (50, Some(Missing::Items)));
    assert_eq!(asked(&fake).len(), 50);
}
