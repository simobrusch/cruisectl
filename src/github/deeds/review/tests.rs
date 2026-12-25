use serde_json::{Value, json};

use uuid::Uuid;

use crate::domain::{Deed, Effort, LineRemark, Made, ReviewKind, Side};
use crate::github::deeds::fixture::{
    about, changes, found, github, head, now, objection, paths, pr, send, with,
};
use crate::github::error::Failed;
use crate::github::fake::{API, Data, Fake, Reply};
use crate::ports::Found;

const REVIEWS: &str = "/repos/shop/pay/pulls/7/reviews";
const FILES: &str = "/repos/shop/pay/pulls/7/files";
const ASK: &str = "/repos/shop/pay/pulls/7/requested_reviewers";
const COPILOT: &str = "/repos/shop/pay/pulls/7/copilot-code-review";
const PATCH: &str = "@@ -8,3 +8,4 @@ fn retry\n one\n-two\n+deux\n+trois\n four";

fn before(pr: &Value) -> Data {
    let file = json!({
        "filename": "src/pay.rs", "status": "modified", "additions": 2, "deletions": 1,
        "patch": PATCH,
    });
    Data::default()
        .query("PrNow", about(pr))
        .page(FILES, json!([file]))
}

fn note(side: Side, line: u32, from: Option<u32>) -> LineRemark {
    LineRemark {
        id: Uuid::nil(),
        path: "src/pay.rs".into(),
        side,
        line,
        from,
        code: String::new(),
        near: None,
        written_at: None,
        body: format!("About line {line}."),
    }
}

fn review(verdict: ReviewKind, body: &str, lines: Vec<LineRemark>) -> Deed {
    Deed::Review {
        pr: pr(),
        head: head(),
        verdict,
        body: body.into(),
        lines,
    }
}

fn takes(fake: &Fake) {
    let body = json!({"id": 5, "node_id": "PRR_5", "state": "APPROVED"});
    fake.on("POST", API, REVIEWS, Reply::json(200, &body));
}

#[tokio::test(start_paused = true)]
async fn one_review_for_all_notes() {
    let (fake, client) = github(before(&now())).await;
    takes(&fake);
    let lines = vec![note(Side::New, 10, Some(9)), note(Side::Old, 9, None)];

    let made = send(
        &client,
        &review(ReviewKind::RequestChanges, "Please.", lines),
    )
    .await;

    assert_eq!(made, Ok(Made::Done));
    assert_eq!(paths(&fake), [format!("POST {REVIEWS}")]);
    assert_eq!(
        changes(&fake)[0].json(),
        json!({
            "commit_id": "a1",
            "event": "REQUEST_CHANGES",
            "body": "Please.",
            "comments": [
                {
                    "path": "src/pay.rs", "body": "About line 10.",
                    "line": 10, "side": "RIGHT", "start_line": 9, "start_side": "RIGHT",
                },
                {
                    "path": "src/pay.rs", "body": "About line 9.",
                    "line": 9, "side": "LEFT",
                },
            ],
        })
    );
}

#[tokio::test(start_paused = true)]
async fn an_approval_needs_no_text() {
    let (fake, client) = github(before(&now())).await;
    takes(&fake);

    send(&client, &review(ReviewKind::Approve, "", vec![]))
        .await
        .expect("a review");

    let expected = json!({"commit_id": "a1", "event": "APPROVE"});
    assert_eq!(changes(&fake)[0].json(), expected);
}

#[tokio::test(start_paused = true)]
async fn what_can_not_be_reviewed_is_said_before_anything_is_sent() {
    let approve = review(ReviewKind::Approve, "", vec![]);
    for (name, value, why) in [
        (
            "headRefOid",
            json!("b2"),
            "shop/pay#7 has other commits now than those you saw. Look at it again.",
        ),
        ("state", json!("MERGED"), "shop/pay#7 is already merged."),
        (
            "viewerDidAuthor",
            json!(true),
            "This is your own pull request. GitHub lets you only comment on it.",
        ),
        (
            "reviews",
            json!({"totalCount": 1}),
            "You began a review on GitHub and didn't send it. Send or delete it there first.",
        ),
    ] {
        let data = before(&with(now(), name, value));
        assert_eq!(objection(data, &approve).await, why);
    }
    let gone = before(&Value::Null);
    let why = "shop/pay#7 isn't on GitHub any more, or your login may not see it.";
    assert_eq!(objection(gone, &approve).await, why);
}

/// GitHub would refuse the whole review for one of them, without saying which.
#[tokio::test(start_paused = true)]
async fn a_note_on_a_line_that_is_not_in_the_change_is_named() {
    let why = |(path, line): (&str, u32)| {
        format!("The note on \"{path}\", line {line}, isn't about a changed part any more.")
    };
    for (note, at) in [
        (note(Side::New, 12, None), ("src/pay.rs", 12)),
        (note(Side::New, 10, Some(7)), ("src/pay.rs", 10)),
        // It is new, so it has no line before.
        (note(Side::Old, 11, None), ("src/pay.rs", 11)),
        (
            LineRemark {
                path: "src/other.rs".into(),
                ..note(Side::New, 9, None)
            },
            ("src/other.rs", 9),
        ),
    ] {
        let deed = review(ReviewKind::Comment, "", vec![note]);
        assert_eq!(objection(before(&now()), &deed).await, why(at));
    }
}

/// What the screen shows of a path can stand for several.
#[tokio::test(start_paused = true)]
async fn a_note_goes_to_the_real_path_or_nowhere() {
    let odd = "src/pay\u{202e}.rs";
    let file = |name: &str| {
        json!({
            "filename": name, "status": "modified", "additions": 2, "deletions": 1, "patch": PATCH,
        })
    };
    let deed = review(ReviewKind::Comment, "", vec![note(Side::New, 9, None)]);

    let (fake, client) = github(before(&now()).page(FILES, json!([file(odd)]))).await;
    takes(&fake);
    send(&client, &deed).await.expect("a review");
    assert_eq!(changes(&fake)[0].json()["comments"][0]["path"], odd);

    let both = before(&now()).page(FILES, json!([file(odd), file("src/pay.rs")]));
    let why =
        "Several files look like \"src/pay.rs\", so nobody knows which one the note is about.";
    assert_eq!(objection(both, &deed).await, why);
}

fn given(state: &str, body: &str, notes: usize) -> Value {
    json!({
        "state": state,
        "body": body,
        "viewerDidAuthor": true,
        "submittedAt": "2026-12-24T10:00:05Z",
        "commit": {"oid": "a1"},
        "comments": {"totalCount": notes},
    })
}

fn all_given(all: &[Value]) -> Data {
    let reviews = json!({"totalCount": all.len(), "nodes": all});
    Data::default().query("LastReviews", about(&json!({"reviews": reviews})))
}

#[tokio::test(start_paused = true)]
async fn a_lost_review_is_found_by_all_that_it_says() {
    let deed = review(
        ReviewKind::RequestChanges,
        "Please.\n",
        vec![note(Side::New, 9, None)],
    );
    let mine = given("CHANGES_REQUESTED", "Please.", 1);
    let made = Found::Made(Made::Done);
    assert_eq!(
        found(all_given(std::slice::from_ref(&mine)), &deed, None).await,
        made
    );

    for other in [
        with(mine.clone(), "viewerDidAuthor", false),
        with(mine.clone(), "state", "APPROVED"),
        with(mine.clone(), "submittedAt", "2026-12-24T10:00:04Z"),
        with(mine.clone(), "submittedAt", Value::Null),
        with(mine.clone(), "commit", json!({"oid": "b2"})),
    ] {
        let found = found(all_given(&[other]), &deed, None).await;
        assert_eq!(found, Found::NotMade(None));
    }
    // It says something else, so the user has to look.
    for other in [
        with(mine.clone(), "body", "No."),
        with(mine.clone(), "comments", json!({"totalCount": 0})),
    ] {
        assert_eq!(
            found(all_given(&[other]), &deed, None).await,
            Found::Unclear
        );
    }
    let twice = all_given(&[mine.clone(), mine.clone()]);
    assert_eq!(found(twice, &deed, None).await, Found::Unclear);

    // The log doesn't keep what the user wrote.
    let known = all_given(&[mine]);
    assert_eq!(
        found(known, &deed.without_text(), None).await,
        Found::Unclear
    );
}

fn set_draft(draft: bool) -> Deed {
    Deed::SetDraft {
        pr: pr(),
        head: head(),
        draft,
    }
}

#[tokio::test(start_paused = true)]
async fn a_draft_goes_to_the_team_and_back() {
    for (draft, name, field) in [
        (false, "MarkReady", "markPullRequestReadyForReview"),
        (true, "ConvertToDraft", "convertPullRequestToDraft"),
    ] {
        let done = json!({field: {"pullRequest": {"isDraft": draft}}});
        let data = before(&with(now(), "isDraft", !draft)).query(name, Reply::graph(&done, &[]));
        let (fake, client) = github(data).await;

        assert_eq!(send(&client, &set_draft(draft)).await, Ok(Made::Done));

        let sent = changes(&fake);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].json()["variables"], json!({"pr": "PR_7"}));
    }
}

#[tokio::test(start_paused = true)]
async fn a_draft_that_changed_is_left_alone() {
    let why = objection(before(&now()), &set_draft(false)).await;
    assert_eq!(why, "shop/pay#7 is no draft any more.");
    let draft = before(&with(now(), "isDraft", true));
    let why = objection(draft, &set_draft(true)).await;
    assert_eq!(why, "shop/pay#7 is a draft already.");

    let pushed = with(with(now(), "isDraft", true), "headRefOid", "b2");
    let why = objection(before(&pushed), &set_draft(false)).await;
    assert_eq!(
        why,
        "shop/pay#7 has other commits now than those you saw. Look at it again."
    );
}

#[tokio::test(start_paused = true)]
async fn a_lost_draft_shows_at_the_pull_request() {
    for (is_draft, expected) in [
        (false, Found::Made(Made::Done)),
        (true, Found::NotMade(None)),
    ] {
        let data = before(&with(now(), "isDraft", is_draft));
        assert_eq!(found(data, &set_draft(false), None).await, expected);
    }
}

fn ask(people: &[&str]) -> Deed {
    Deed::AskReviewers {
        pr: pr(),
        head: head(),
        people: people.iter().map(ToString::to_string).collect(),
    }
}

fn asked(people: &[&str], teams: &[&str]) -> Value {
    let people: Vec<_> = people.iter().map(|name| json!({"login": name})).collect();
    let teams: Vec<_> = teams.iter().map(|name| json!({"slug": name})).collect();
    json!({"requested_reviewers": people, "requested_teams": teams})
}

#[tokio::test(start_paused = true)]
async fn people_and_teams_are_asked_at_once() {
    let (fake, client) = github(before(&now())).await;
    let reply = Reply::json(201, &asked(&["Lena", "sam"], &["backend"]));
    fake.on("POST", API, ASK, reply);

    let made = send(&client, &ask(&["lena", "shop/backend"])).await;

    assert_eq!(made, Ok(Made::Done));
    let expected = json!({"reviewers": ["lena"], "team_reviewers": ["backend"]});
    assert_eq!(changes(&fake)[0].json(), expected);
}

#[tokio::test(start_paused = true)]
async fn somebody_who_was_not_asked_is_never_said_to_be() {
    let (fake, client) = github(before(&now())).await;
    let reply = Reply::json(201, &asked(&["lena"], &[]));
    fake.on("POST", API, ASK, reply);
    let made = send(&client, &ask(&["lena", "sam"])).await;
    assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");

    for (people, expected) in [
        (&["lena", "sam"][..], Found::Made(Made::Done)),
        (&["lena"], Found::Unclear),
        (&[], Found::NotMade(None)),
    ] {
        let data = before(&now()).page(
            ASK,
            json!({
                "users": people.iter().map(|name| json!({"login": name})).collect::<Vec<_>>(),
                "teams": [],
            }),
        );
        assert_eq!(found(data, &ask(&["lena", "sam"]), None).await, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_team_of_somebody_else_is_not_asked() {
    let why = objection(before(&now()), &ask(&["other/backend"])).await;
    assert_eq!(why, "other/backend isn't a team of shop.");
}

/// That costs money, and the question about people doesn't say so.
#[tokio::test(start_paused = true)]
async fn copilot_is_never_asked_like_a_person() {
    for name in ["Copilot", "@copilot", "copilot-pull-request-reviewer[bot]"] {
        let why = objection(before(&now()), &ask(&["lena", name])).await;
        assert!(why.contains("can cost money"), "{why}");
    }
}

fn copilot(effort: Effort) -> Deed {
    Deed::AskCopilot {
        pr: pr(),
        head: head(),
        effort,
    }
}

#[tokio::test(start_paused = true)]
async fn copilot_gets_the_effort_that_the_user_chose() {
    for (effort, name) in [
        (Effort::Lite, "lite"),
        (Effort::Balanced, "balanced"),
        (Effort::Max, "max"),
    ] {
        let (fake, client) = github(before(&now())).await;
        fake.on("POST", API, COPILOT, Reply::json(201, &json!({})));
        assert_eq!(send(&client, &copilot(effort)).await, Ok(Made::Done));
        assert_eq!(changes(&fake)[0].json(), json!({"review_effort": name}));
    }
}

/// Each review costs money, so nobody may ask twice by accident.
#[tokio::test(start_paused = true)]
async fn a_lost_wish_to_copilot_is_only_found_or_unclear() {
    let event = |login: &str, by: u64, at: &str| {
        json!({
            "createdAt": at,
            "actor": {"databaseId": by},
            "requestedReviewer": {"login": login},
        })
    };
    let at = "2026-12-24T10:00:05Z";
    for (event, expected) in [
        (
            event("copilot-pull-request-reviewer", 101, at),
            Found::Made(Made::Done),
        ),
        (event("lena", 101, at), Found::Unclear),
        (event("Copilot", 102, at), Found::Unclear),
        (
            event("Copilot", 101, "2026-12-24T10:00:04Z"),
            Found::Unclear,
        ),
    ] {
        let pr = json!({"timelineItems": {"nodes": [event]}});
        let data = Data::default().query("LastWishes", about(&pr));
        assert_eq!(found(data, &copilot(Effort::Lite), None).await, expected);
    }
}
