use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::domain::{Deed, Made, MergeMethod, Sha};
use crate::github::deeds::fixture::{
    about, changes, found, found_since, github, head, objection, paths, pr, send, with,
};
use crate::github::error::Failed;
use crate::github::fake::{API, Data, Fake, Reply};
use crate::ports::Found;

const MERGE: &str = "/repos/shop/pay/pulls/7/merge-async";
const ID: &str = "3f1c";
const METHODS: [(MergeMethod, &str); 3] = [
    (MergeMethod::Merge, "merge"),
    (MergeMethod::Squash, "squash"),
    (MergeMethod::Rebase, "rebase"),
];

fn merge(method: impl Into<Option<MergeMethod>>) -> Deed {
    Deed::Merge {
        pr: pr(),
        head: head(),
        base: "main".into(),
        method: method.into(),
        title: "Retry failed webhooks (#7)".into(),
        body: "They got lost.\n\nNow they don't.".into(),
    }
}

/// The pull request right before a merge.
fn now() -> Value {
    json!({
        "state": "OPEN",
        "isDraft": false,
        "headRefOid": "a1",
        "baseRefName": "main",
        "isInMergeQueue": false,
        "isMergeQueueEnabled": false,
        "stack": null,
    })
}

fn before(pr: &Value) -> Data {
    let repo = json!({
        "mergeCommitAllowed": true,
        "squashMergeAllowed": true,
        "rebaseMergeAllowed": true,
        "pullRequest": pr,
    });
    Data::default().query("MergeNow", Reply::graph(&json!({"repository": repo}), &[]))
}

/// GitHub's answer to a wish to merge.
fn answer(status: &str, details: &Value) -> Value {
    json!({"status": status, "details": details})
}

fn waits(id: &str, head: &str, method: &str) -> Value {
    let details = json!({
        "message": "Merge request accepted",
        "uuid": id,
        "merge_method": method,
        "merge_action": "direct_merge",
        "expected_head_sha": head,
    });
    answer("pending", &details)
}

fn says(fake: &Fake, status: u16, body: &Value) {
    fake.on("PUT", API, MERGE, Reply::json(status, body));
}

#[tokio::test(start_paused = true)]
async fn a_new_head_is_never_merged() {
    let pushed = with(now(), "headRefOid", "b2");
    assert_eq!(
        objection(before(&pushed), &merge(MergeMethod::Squash)).await,
        "shop/pay#7 has other commits now than those you saw. Look at it again."
    );

    // Somebody can push a moment later, so GitHub has to compare it too.
    let (fake, client) = github(before(&now())).await;
    says(&fake, 202, &waits(ID, "a1", "squash"));
    let made = send(&client, &merge(MergeMethod::Squash)).await;
    assert_eq!(made, Ok(Made::Pending(Some(ID.into()))));
    assert_eq!(changes(&fake)[0].json()["sha"], "a1");
}

#[tokio::test(start_paused = true)]
async fn a_merge_goes_out_as_the_user_saw_it() {
    for (method, name) in METHODS {
        let (fake, client) = github(before(&now())).await;
        says(&fake, 202, &waits(ID, "a1", name));

        send(&client, &merge(method)).await.expect("a merge");

        assert_eq!(paths(&fake), [format!("PUT {MERGE}")]);
        let mut expected = json!({
            "sha": "a1", "merge_action": "direct_merge", "merge_method": name,
        });
        // It makes no commit of its own.
        if method != MergeMethod::Rebase {
            expected["commit_title"] = "Retry failed webhooks (#7)".into();
            expected["commit_message"] = "They got lost.\n\nNow they don't.".into();
        }
        assert_eq!(changes(&fake)[0].json(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn bypass_is_never_sent() {
    let methods = METHODS.map(|(method, name)| (Some(method), name));
    for (method, name) in methods.into_iter().chain([(None, "squash")]) {
        let pr = with(now(), "isMergeQueueEnabled", method.is_none());
        let (fake, client) = github(before(&pr)).await;
        says(&fake, 202, &waits(ID, "a1", name));
        send(&client, &merge(method)).await.expect("a merge");
        let sent = changes(&fake)[0].json();
        assert!(!sent.to_string().contains("bypass"), "{sent}");
    }
}

#[tokio::test(start_paused = true)]
async fn queued_is_not_merged() {
    let pr = with(now(), "isMergeQueueEnabled", true);
    let (fake, client) = github(before(&pr)).await;
    says(
        &fake,
        200,
        &answer("enqueued", &json!({"message": "Added"})),
    );

    let made = send(&client, &merge(None)).await;

    assert_eq!(made, Ok(Made::Queued));
    // The queue decides about the rest.
    let expected = json!({"sha": "a1", "merge_action": "merge_queue"});
    assert_eq!(changes(&fake)[0].json(), expected);

    let later = answer("enqueued", &json!({"message": "Added"}));
    let data = Data::default().page(&format!("{MERGE}/{ID}"), later);
    let found = found(data, &merge(None), Some(ID)).await;
    assert_eq!(found, Found::Made(Made::Queued));
}

/// The user has agreed to the one and not to the other.
#[tokio::test(start_paused = true)]
async fn a_queue_that_comes_or_goes_stops_the_merge() {
    let queued = before(&with(now(), "isMergeQueueEnabled", true));
    assert_eq!(
        objection(queued, &merge(MergeMethod::Squash)).await,
        "shop/pay#7 has to go through a merge queue now. Look at it again."
    );
    assert_eq!(
        objection(before(&now()), &merge(None)).await,
        "There is no merge queue any more. Look at it again."
    );
}

#[tokio::test(start_paused = true)]
async fn a_merge_that_is_done_at_once_names_its_commit() {
    let (fake, client) = github(before(&now())).await;
    let details = json!({"message": "Merged", "sha": "c3"});
    says(&fake, 200, &answer("merged", &details));

    let made = send(&client, &merge(MergeMethod::Merge)).await;

    assert_eq!(made, Ok(Made::Merged(Sha("c3".into()))));
}

#[tokio::test(start_paused = true)]
async fn what_can_not_be_merged_is_said_before_anything_is_sent() {
    for (name, value, why) in [
        ("state", json!("MERGED"), "shop/pay#7 is already merged."),
        ("state", json!("CLOSED"), "shop/pay#7 is already closed."),
        (
            "isDraft",
            json!(true),
            "shop/pay#7 is a draft. Send it to the team first.",
        ),
        (
            "isInMergeQueue",
            json!(true),
            "shop/pay#7 is in the merge queue already.",
        ),
    ] {
        let data = before(&with(now(), name, value));
        assert_eq!(objection(data, &merge(MergeMethod::Squash)).await, why);
    }
}

#[tokio::test(start_paused = true)]
async fn a_stack_is_refused() {
    let data = before(&with(now(), "stack", json!({"number": 3})));

    let why = objection(data, &merge(MergeMethod::Squash)).await;

    let expected = "shop/pay#7 is part of a stack, and a merge would take others along. Merge it \
                    in the browser.";
    assert_eq!(why, expected);
}

#[tokio::test(start_paused = true)]
async fn a_method_that_the_repo_does_not_allow_is_not_sent() {
    let repo = json!({
        "mergeCommitAllowed": false,
        "squashMergeAllowed": true,
        "rebaseMergeAllowed": false,
        "pullRequest": now(),
    });
    let reply = Reply::graph(&json!({"repository": repo}), &[]);
    for method in [MergeMethod::Merge, MergeMethod::Rebase] {
        let data = Data::default().query("MergeNow", reply.clone());
        let why = objection(data, &merge(method)).await;
        assert_eq!(
            why,
            "shop/pay doesn't allow this way of merging any more. Look at it again."
        );
    }
}

/// Nobody can ask for a second one, so this may be ours with a lost answer.
#[tokio::test(start_paused = true)]
async fn a_merge_that_waits_already_is_taken_up() {
    let (fake, client) = github(before(&now())).await;
    says(&fake, 409, &waits(ID, "a1", "squash"));
    let made = send(&client, &merge(MergeMethod::Squash)).await;
    assert_eq!(made, Ok(Made::Pending(Some(ID.into()))));

    for (head, method) in [("b2", "squash"), ("a1", "merge")] {
        let (fake, client) = github(before(&now())).await;
        says(&fake, 409, &waits(ID, head, method));
        let made = send(&client, &merge(MergeMethod::Squash)).await;
        let why = "Another merge of this pull request is on its way already. Wait for its end.";
        assert_eq!(made, Err(Failed::Conflict(why.into())));
    }
}

#[tokio::test(start_paused = true)]
async fn github_says_why_it_does_not_merge() {
    let (fake, client) = github(before(&now())).await;
    let details = json!({"message": "Pull Request is still a draft"});
    says(&fake, 400, &answer("failed", &details));
    let made = send(&client, &merge(MergeMethod::Squash)).await;
    let why = "Pull Request is still a draft";
    assert_eq!(made, Err(Failed::Refused(why.into())));

    // Something else may have answered.
    for body in [json!({}), answer("odd", &json!({})), json!([])] {
        let (fake, client) = github(before(&now())).await;
        says(&fake, 200, &body);
        let made = send(&client, &merge(MergeMethod::Squash)).await;
        assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_merge_is_asked_for_by_its_id() {
    let path = format!("{MERGE}/{ID}");
    let why = "2 of 3 required status checks are expected.";
    for (page, expected) in [
        (
            waits(ID, "a1", "squash"),
            Found::Made(Made::Pending(Some(ID.into()))),
        ),
        (
            answer("merged", &json!({"message": "", "sha": "c3"})),
            Found::Made(Made::Merged(Sha("c3".into()))),
        ),
        (
            answer("failed", &json!({"message": why})),
            Found::NotMade(Some(why.into())),
        ),
        (answer("odd", &json!({})), Found::Unclear),
    ] {
        let data = Data::default().page(&path, page);
        let found = found(data, &merge(MergeMethod::Squash), Some(ID)).await;
        assert_eq!(found, expected);
    }
}

/// The pull request after a merge that did nothing yet.
fn later() -> Value {
    json!({
        "state": "OPEN",
        "headRefOid": "a1",
        "baseRefName": "main",
        "isInMergeQueue": false,
        "mergeCommit": null,
    })
}

/// GitHub forgets the ID after a day.
#[tokio::test(start_paused = true)]
async fn a_merge_without_an_id_shows_at_the_pull_request() {
    let later = later();
    let merged = with(later.clone(), "state", "MERGED");
    let merged = with(merged, "mergeCommit", json!({"oid": "c3"}));
    let moved = "It has other commits now than those you saw, and wasn't merged.";
    let others = "It was merged with other commits than those you saw.";
    let not_made = |why: &str| Found::NotMade(Some(why.into()));
    for (pr, without_id, with_id) in [
        (
            merged.clone(),
            Found::Made(Made::Merged(Sha("c3".into()))),
            Found::Made(Made::Merged(Sha("c3".into()))),
        ),
        (
            with(merged, "headRefOid", "b2"),
            not_made(others),
            not_made(others),
        ),
        (
            with(later.clone(), "isInMergeQueue", true),
            Found::Made(Made::Queued),
            Found::Made(Made::Queued),
        ),
        (
            with(later.clone(), "headRefOid", "b2"),
            not_made(moved),
            not_made(moved),
        ),
        (
            with(later.clone(), "state", "CLOSED"),
            not_made("It was closed without a merge."),
            not_made("It was closed without a merge."),
        ),
        // Without an ID it can still be on its way.
        (later, Found::Unclear, Found::NotMade(None)),
    ] {
        let data = || Data::default().query("MergeLater", about(&pr));
        let deed = merge(MergeMethod::Squash);
        assert_eq!(found(data(), &deed, None).await, without_id, "{pr}");
        assert_eq!(found(data(), &deed, Some(ID)).await, with_id, "{pr}");
    }
}

/// GitHub forgets the ID only after a day, so before that it says nothing.
#[tokio::test(start_paused = true)]
async fn a_merge_that_github_does_not_know_is_not_surely_undone() {
    for (hours, expected) in [(1, Found::Unclear), (25, Found::NotMade(None))] {
        let data = Data::default().query("MergeLater", about(&later()));
        let since = Timestamp::now() - SignedDuration::from_hours(hours);
        let deed = merge(MergeMethod::Squash);
        let found = found_since(data, &deed, Some(ID), since).await;
        assert_eq!(found, expected, "{hours} hours");
    }
}

/// Somebody can choose another target after the user saw it.
#[tokio::test(start_paused = true)]
async fn nothing_is_merged_into_another_branch_than_the_one_in_the_question() {
    let other = with(now(), "baseRefName", "release/production");
    assert_eq!(
        objection(before(&other), &merge(MergeMethod::Squash)).await,
        "It goes into another branch now. Look at it again."
    );

    // Or in the moment after the last look. Then nobody may call it done.
    let merged = with(later(), "state", "MERGED");
    let merged = with(merged, "mergeCommit", json!({"oid": "c3"}));
    let elsewhere = with(merged, "baseRefName", "release/production");
    let data = Data::default().query("MergeLater", about(&elsewhere));
    let found = found(data, &merge(MergeMethod::Squash), None).await;
    let why = "It was merged into another branch than the one you saw.";
    assert_eq!(found, Found::NotMade(Some(why.into())));
}

fn delete() -> Deed {
    Deed::DeleteBranch {
        pr: pr(),
        branch: "feat/7".into(),
        head: head(),
    }
}

/// A merged pull request and its branch.
fn branch() -> Value {
    json!({
        "id": "R_1",
        "defaultBranchRef": {"name": "main"},
        "ref": {"target": {"oid": "a1"}},
        "into": {"totalCount": 0},
        "from": {"totalCount": 0},
        "pullRequest": {
            "state": "MERGED",
            "headRefOid": "a1",
            "headRefName": "feat/7",
            "isCrossRepository": false,
        },
    })
}

fn of_branch(repo: &Value) -> Data {
    Data::default().query("BranchNow", Reply::graph(&json!({"repository": repo}), &[]))
}

fn deleted() -> Reply {
    Reply::graph(&json!({"updateRefs": {"clientMutationId": null}}), &[])
}

/// GitHub compares the commit itself, so nobody's work can get lost in between.
#[tokio::test(start_paused = true)]
async fn a_branch_goes_only_at_the_commit_that_was_merged() {
    let (fake, client) = github(of_branch(&branch()).query("DeleteBranch", deleted())).await;

    assert_eq!(send(&client, &delete()).await, Ok(Made::Done));

    let zeros = "0".repeat(40);
    assert_eq!(
        changes(&fake)[0].json()["variables"],
        json!({"repo": "R_1", "branch": "refs/heads/feat/7", "head": "a1", "none": zeros})
    );
}

#[tokio::test(start_paused = true)]
async fn a_branch_that_somebody_needs_stays() {
    let set = |path: &str, value: Value| {
        let mut repo = branch();
        *repo.pointer_mut(path).expect("a field") = value;
        repo
    };
    for (repo, why) in [
        (
            set("/pullRequest/state", json!("OPEN")),
            "shop/pay#7 isn't merged, so its branch stays.",
        ),
        (
            set("/pullRequest/headRefOid", json!("b2")),
            "shop/pay#7 has other commits now than those you saw. Look at it again.",
        ),
        (
            set("/pullRequest/headRefName", json!("feat/8")),
            "This isn't the branch of shop/pay#7.",
        ),
        (
            set("/pullRequest/isCrossRepository", json!(true)),
            "This isn't the branch of shop/pay#7.",
        ),
        (
            set("/ref", Value::Null),
            "The branch is gone already. GitHub can delete it on its own.",
        ),
        (
            set("/ref/target/oid", json!("b2")),
            "The branch has commits that weren't merged, so it stays.",
        ),
        (
            set("/defaultBranchRef/name", json!("feat/7")),
            "This is the default branch, so it stays.",
        ),
        (
            set("/defaultBranchRef", Value::Null),
            "Nobody knows which branch is the default one, so this one stays.",
        ),
        (
            set("/into/totalCount", json!(1)),
            "Another open pull request needs this branch, so it stays.",
        ),
        (
            set("/from/totalCount", json!(1)),
            "Another open pull request needs this branch, so it stays.",
        ),
    ] {
        assert_eq!(objection(of_branch(&repo), &delete()).await, why);
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_deletion_shows_at_the_branch() {
    for (path, value, expected) in [
        ("/ref", Value::Null, Found::Made(Made::Done)),
        ("/ref/target/oid", json!("a1"), Found::NotMade(None)),
        (
            "/ref/target/oid",
            json!("b2"),
            Found::NotMade(Some("The branch has new commits.".into())),
        ),
    ] {
        let mut repo = branch();
        *repo.pointer_mut(path).expect("a field") = value;
        assert_eq!(found(of_branch(&repo), &delete(), None).await, expected);
    }
}

/// The pull request can be gone by then, and that proves nothing.
#[tokio::test(start_paused = true)]
async fn an_unknown_pull_request_was_not_surely_left_alone() {
    let data = Data::default().query("MergeLater", about(&Value::Null));
    let found = found(data, &merge(MergeMethod::Squash), None).await;
    assert_eq!(found, Found::Unclear);
}
