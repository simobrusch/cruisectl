use serde_json::{Value, json};

use super::{NO_DRAFT, plan};
use crate::domain::{Deed, Made, NewPr, PrId, Sha};
use crate::github::deeds::fixture::{changes, found, github, objection, paths, pr, send, with};
use crate::github::error::Failed;
use crate::github::fake::{API, Data, Reply};
use crate::github::reader::Reader;
use crate::ports::{Found, Sent};

const PULLS: &str = "/repos/shop/pay/pulls";

fn open(draft: bool) -> Deed {
    Deed::Open {
        repo: "shop/pay".into(),
        branch: "feat/7".into(),
        base: "main".into(),
        title: "Retry failed webhooks".into(),
        body: "## Why\n".into(),
        draft,
    }
}

/// A pull request of the branch.
fn listed(number: u32) -> Value {
    json!({
        "number": number,
        "state": "open",
        "created_at": "2026-12-24T10:00:05Z",
        "user": {"id": 101},
        "head": {"ref": "feat/7"},
        "base": {"ref": "main"},
    })
}

fn all(prs: &[Value]) -> Data {
    Data::default().page(PULLS, json!(prs))
}

#[tokio::test(start_paused = true)]
async fn a_pull_request_opens_as_the_user_wrote_it() {
    for draft in [true, false] {
        let (fake, client) = github(all(&[])).await;
        fake.on("POST", API, PULLS, Reply::json(201, &listed(7)));

        let made = send(&client, &open(draft)).await;

        assert_eq!(made, Ok(Made::Opened(pr())));
        assert_eq!(paths(&fake), [format!("POST {PULLS}")]);
        assert_eq!(
            changes(&fake)[0].json(),
            json!({
                "title": "Retry failed webhooks",
                "body": "## Why\n",
                "head": "feat/7",
                "base": "main",
                "draft": draft,
            })
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_branch_with_an_open_pull_request_gets_no_second_one() {
    // Also into another branch: whoever wants two can do that on GitHub.
    for pr in [listed(7), with(listed(7), "base", json!({"ref": "next"}))] {
        let why = objection(all(&[pr]), &open(true)).await;
        assert_eq!(why, "The branch has a pull request already: shop/pay#7.");
    }
    let (fake, client) = github(all(&[])).await;
    fake.on("POST", API, PULLS, Reply::json(201, &listed(7)));
    send(&client, &open(true)).await.expect("a pull request");
    let seen = fake.seen().into_iter();
    let mut asked = seen.filter(|seen| seen.method == "GET" && seen.url.path() == PULLS);
    let query: Vec<_> = asked
        .next()
        .expect("a look")
        .url
        .query_pairs()
        .into_owned()
        .collect();
    for (name, value) in [("head", "shop:feat/7"), ("state", "open")] {
        assert!(query.contains(&(name.into(), value.into())), "{query:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_reason_against_a_pull_request_is_githubs_own() {
    let (fake, client) = github(all(&[])).await;
    let error = json!({"message": "No commits between main and feat/7"});
    let body = json!({"message": "Validation Failed", "errors": [error]});
    fake.on("POST", API, PULLS, Reply::json(422, &body));

    let made = send(&client, &open(true)).await;

    let why = "Validation Failed: No commits between main and feat/7";
    assert_eq!(made, Err(Failed::Refused(why.into())));
}

#[tokio::test(start_paused = true)]
async fn without_drafts_no_pull_request_is_opened() {
    let (fake, client) = github(all(&[])).await;
    let error = "Draft pull requests are not supported in this repository.";
    let body = json!({"message": error, "documentation_url": "https://docs.example"});
    fake.on("POST", API, PULLS, Reply::json(422, &body));

    let made = send(&client, &open(true)).await;

    assert_eq!(made, Err(Failed::Refused(NO_DRAFT.into())));
    assert_eq!(changes(&fake).len(), 1, "and no other one");
}

#[tokio::test(start_paused = true)]
async fn an_open_pull_request_counts_more_than_a_newer_closed_one() {
    let closed = with(listed(8), "state", "closed");
    let found = found(all(&[closed, listed(7)]), &open(true), None).await;
    assert_eq!(found, Found::Made(Made::Opened(pr())));
}

#[tokio::test(start_paused = true)]
async fn a_lost_open_finds_the_pr() {
    let mine = listed(7);
    let made = Found::Made(Made::Opened(pr()));
    assert_eq!(
        found(all(std::slice::from_ref(&mine)), &open(true), None).await,
        made
    );
    // It is closed again already.
    let closed = with(mine.clone(), "state", "closed");
    assert_eq!(
        found(all(std::slice::from_ref(&closed)), &open(true), None).await,
        made
    );

    for other in [
        with(mine.clone(), "user", json!({"id": 102})),
        with(mine.clone(), "user", Value::Null),
        with(mine.clone(), "head", json!({"ref": "feat/70"})),
        with(mine.clone(), "base", json!({"ref": "next"})),
        // It was there before.
        with(closed, "created_at", "2026-12-24T10:00:04Z"),
    ] {
        let found = found(all(&[other]), &open(true), None).await;
        assert_eq!(found, Found::NotMade(None));
    }
}

/// The user can have logged in as somebody else since.
#[tokio::test(start_paused = true)]
async fn a_lost_open_of_an_earlier_login_is_found_too() {
    let find = async |by: u64| {
        let theirs = with(listed(7), "user", json!({"id": by}));
        let (_fake, client) = github(all(&[theirs])).await;
        let sent = Sent {
            earlier: vec!["102".into()],
            ..Sent::default()
        };
        let reader = Reader::new(client.for_user());
        super::find(&reader, &open(true), &sent).await
    };
    let made = Found::Made(Made::Opened(pr()));
    for ours in [101, 102] {
        assert_eq!(find(ours).await, Ok(made.clone()));
    }
    assert_eq!(find(103).await, Ok(Found::NotMade(None)));
}

/// What GitHub has of the branch.
fn branch() -> Value {
    json!({
        "defaultBranchRef": {
            "name": "main",
            "compare": {
                "aheadBy": 1,
                "commits": {"nodes": [{
                    "messageHeadline": "Retry failed webhooks",
                    "messageBody": "They got lost.",
                }]},
            },
        },
        "ref": {"target": {"oid": "a1"}},
        "pullRequests": {"nodes": []},
        "pullRequestTemplates": [{"filename": "pull_request_template.md", "body": "## Why\r\n"}],
    })
}

async fn planned(repo: &Value) -> Result<NewPr, Failed> {
    let reply = Reply::graph(&json!({"repository": repo}), &[]);
    let (fake, client) = github(Data::default().query("NewPr", reply)).await;
    let plan = plan(&Reader::new(client.for_user()), "shop/pay", "feat/7").await;
    assert!(changes(&fake).is_empty());
    plan
}

#[tokio::test(start_paused = true)]
async fn a_new_pull_request_starts_with_the_template_and_the_commit() {
    let plan = planned(&branch()).await;

    let expected = NewPr {
        head: Some(Sha("a1".into())),
        base: "main".into(),
        title: "Retry failed webhooks".into(),
        body: "## Why\n".into(),
        existing: None,
    };
    assert_eq!(plan, Ok(expected));
}

#[tokio::test(start_paused = true)]
async fn several_commits_give_no_title() {
    let mut repo = branch();
    repo["defaultBranchRef"]["compare"]["aheadBy"] = json!(2);
    let plan = planned(&repo).await.expect("a plan");
    assert_eq!(plan.title, "");
}

#[tokio::test(start_paused = true)]
async fn without_a_template_the_commit_says_what_changed() {
    let with_templates = |all: Value| with(branch(), "pullRequestTemplates", all);
    let named = |name: &str, body: &str| json!({"filename": name, "body": body});
    for (templates, body) in [
        (json!([]), "They got lost."),
        (Value::Null, "They got lost."),
        // Any of them can be the right one.
        (
            json!([named("bug.md", "Bug"), named("feature.md", "New")]),
            "",
        ),
        (
            json!([
                named("bug.md", "Bug"),
                named("PULL_REQUEST_TEMPLATE.md", "Usual")
            ]),
            "Usual",
        ),
        (json!([named("bug.md", "Bug")]), "Bug"),
    ] {
        let plan = planned(&with_templates(templates)).await.expect("a plan");
        assert_eq!(plan.body, body);
    }
}

#[tokio::test(start_paused = true)]
async fn a_branch_that_is_not_pushed_has_no_commit() {
    let mut repo = with(branch(), "ref", Value::Null);
    repo["defaultBranchRef"]["compare"] = Value::Null;
    let plan = planned(&repo).await.expect("a plan");
    assert_eq!((plan.head, plan.title.as_str()), (None, ""));
}

#[tokio::test(start_paused = true)]
async fn the_open_pull_request_of_the_branch_is_named() {
    let of = |is_cross: bool| json!({"nodes": [{"number": 7, "isCrossRepository": is_cross}]});
    let ours = with(branch(), "pullRequests", of(false));
    let id = PrId {
        repo: "shop/pay".into(),
        number: 7,
    };
    assert_eq!(planned(&ours).await.expect("a plan").existing, Some(id));
    // A fork can have a branch of the same name.
    let theirs = with(branch(), "pullRequests", of(true));
    assert_eq!(planned(&theirs).await.expect("a plan").existing, None);
}

/// Nothing hidden may get into a text that goes out under the user's name.
#[tokio::test(start_paused = true)]
async fn the_proposal_has_nothing_that_the_user_can_not_see() {
    let mut repo = branch();
    repo["defaultBranchRef"]["compare"]["commits"]["nodes"][0]["messageHeadline"] =
        json!("Retry\u{202e} it");
    repo["pullRequestTemplates"][0]["body"] = json!("One\u{1b}[2J\n\n\tTwo\u{200b}");
    let plan = planned(&repo).await.expect("a plan");
    assert_eq!(plan.title, "Retry it");
    assert!(
        !plan.body.contains(['\u{1b}', '\u{200b}', '\t']),
        "{:?}",
        plan.body
    );
    assert!(plan.body.starts_with("One"));
}
