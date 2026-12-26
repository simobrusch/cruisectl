use serde_json::{Value, json};

use super::read;
use crate::domain::Person;
use crate::github::error::Failed;
use crate::github::fake::{Data, Reply};
use crate::github::reader::Reader;
use crate::github::tests::start;
use crate::ports::{AboutRepo, NamedTemplate};

fn repo() -> Value {
    json!({
        "visibility": "PRIVATE",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": {"nodes": [{"title": "feat: pay by card"}, {"title": "fix: round totals"}]},
        "pullRequestTemplates": [{"filename": "pull_request_template.md", "body": "## Why\r\n"}],
    })
}

async fn about(repo: &Value) -> Result<AboutRepo, Failed> {
    answered(Reply::graph(&json!({"repository": repo}), &[])).await
}

async fn answered(reply: Reply) -> Result<AboutRepo, Failed> {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    let (_fake, client) = start(data.query("AboutRepo", reply)).await;
    read(&Reader::new(client.for_user()), "shop/pay").await
}

#[tokio::test(start_paused = true)]
async fn what_a_pull_request_needs_to_know_is_read_at_once() {
    let about = about(&repo()).await.expect("an answer");

    let expected = AboutRepo {
        me: Person {
            id: "101".into(),
            name: "alex".into(),
        },
        is_public: Some(false),
        base: "main".into(),
        titles: vec!["feat: pay by card".into(), "fix: round totals".into()],
        templates: vec![NamedTemplate {
            name: "pull_request_template.md".into(),
            text: Some("## Why\r\n".into()),
        }],
    };
    assert_eq!(about, expected);
}

#[tokio::test(start_paused = true)]
async fn only_a_known_word_makes_a_repo_private() {
    for (visibility, is_public) in [
        (json!("PRIVATE"), Some(false)),
        (json!("INTERNAL"), Some(false)),
        (json!("PUBLIC"), Some(true)),
        (json!("SOMETHING_NEW"), None),
        (Value::Null, None),
    ] {
        let mut repo = repo();
        repo["visibility"] = visibility.clone();
        let about = about(&repo).await.expect("an answer");
        assert_eq!(about.is_public, is_public, "{visibility}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_repo_without_a_branch_has_nothing_to_open() {
    let mut repo = repo();
    repo["defaultBranchRef"] = Value::Null;
    let why = "shop/pay has no branch yet.";
    assert_eq!(about(&repo).await, Err(Failed::Refused(why.into())));
}

#[tokio::test(start_paused = true)]
async fn an_answer_with_a_gap_is_no_answer() {
    let error = ("FORBIDDEN", "repository.pullRequestTemplates");
    let reply = Reply::graph(&json!({"repository": repo()}), &[error]);
    assert!(answered(reply).await.is_err());
}
