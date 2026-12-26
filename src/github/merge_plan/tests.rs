use std::mem::take;

use serde_json::{Value, json};

use crate::domain::{
    Content, Gap, MergeBlock, MergeMethod, MergePlan, MergeState, MergeWay, PrId, Sha, Subject,
};
use crate::github::fake::Reply;
use crate::github::prs::tests::{ROLLUP, rollup, run};
use crate::github::repos::tests::{World, node};
use crate::ports::{GitHub, PortError};

const PAY: &str = "shop/pay";

/// What GitHub proposes for a merge.
fn proposal() -> Value {
    json!({
        "mergeCommitAllowed": true,
        "squashMergeAllowed": true,
        "rebaseMergeAllowed": true,
        "viewerDefaultMergeMethod": "SQUASH",
        "deleteBranchOnMerge": true,
        "pullRequest": {
            "headRefOid": "a1",
            "baseRefName": "main",
            "isMergeQueueEnabled": false,
            "stack": null,
            "mergeTitle": "Merge pull request #7 from shop/feat/7",
            "mergeBody": "Retry failed webhooks",
            "squashTitle": "Retry failed webhooks (#7)",
            "squashBody": "* one\r\n* two\u{202e}",
        },
    })
}

async fn world(proposal: &Value) -> World {
    let world = World::new(&[PAY], &[7]).await;
    let reply = Reply::graph(&json!({"repository": proposal}), &[]);
    world.fake.edit(|github| {
        *github = take(github).query("MergePlan", reply);
    });
    world
}

async fn look(world: &World) -> Result<MergePlan, PortError> {
    let id = PrId {
        repo: PAY.into(),
        number: 7,
    };
    match world.cloud.look(&Subject::MergePlan(id)).await? {
        Content::MergePlan(plan) => Ok(plan),
        other => panic!("{other:?}"),
    }
}

async fn plan(world: &World) -> MergePlan {
    look(world).await.expect("a plan")
}

fn methods(plan: &MergePlan) -> Vec<MergeMethod> {
    plan.ways.iter().map(|way| way.method).collect()
}

#[tokio::test(start_paused = true)]
async fn a_plan_has_what_github_proposes() {
    let plan = plan(&world(&proposal()).await).await;

    let way = |method, title: &str, body: &str| MergeWay {
        method,
        title: title.into(),
        body: body.into(),
    };
    assert_eq!(
        plan.ways,
        [
            way(
                MergeMethod::Squash,
                "Retry failed webhooks (#7)",
                "* one\n* two"
            ),
            way(
                MergeMethod::Merge,
                "Merge pull request #7 from shop/feat/7",
                "Retry failed webhooks"
            ),
            way(MergeMethod::Rebase, "", ""),
        ]
    );
    assert_eq!((plan.head, plan.base), (Sha("a1".into()), "main".into()));
    assert_eq!(plan.merge, MergeState::Ready);
    assert!(!plan.has_queue && !plan.is_stacked && plan.deletes_branch);
}

#[tokio::test(start_paused = true)]
async fn a_method_that_is_not_allowed_is_not_offered() {
    use MergeMethod::{Merge, Rebase, Squash};
    let mut repo = proposal();
    repo["mergeCommitAllowed"] = json!(false);
    assert_eq!(methods(&plan(&world(&repo).await).await), [Squash, Rebase]);

    // The rules of the branch can allow less than its repo.
    let only = |all: Value| {
        json!([{
            "type": "pull_request", "parameters": {"allowed_merge_methods": all},
        }])
    };
    for (rules, expected) in [
        (only(json!(["rebase"])), &[Rebase][..]),
        (
            only(json!(["merge", "squash", "rebase"])),
            &[Squash, Merge, Rebase],
        ),
        (only(Value::Null), &[Squash, Merge, Rebase]),
        (
            json!([{"type": "required_linear_history"}]),
            &[Squash, Rebase],
        ),
    ] {
        let world = world(&proposal()).await;
        world.rules(rules);
        assert_eq!(methods(&plan(&world).await), expected);
    }

    // So can its older protection.
    let world = world(&proposal()).await;
    world.protect(json!({
        "requiredStatusCheckContexts": [],
        "requiresCodeOwnerReviews": false,
        "requiresConversationResolution": false,
        "requiresLinearHistory": true,
        "requiresSignatures": false,
    }));
    assert_eq!(methods(&plan(&world).await), [Squash, Rebase]);
}

#[tokio::test(start_paused = true)]
async fn a_queue_and_a_stack_are_named() {
    for (name, value) in [
        ("isMergeQueueEnabled", json!(true)),
        ("stack", json!({"number": 3})),
    ] {
        let mut repo = proposal();
        repo["pullRequest"][name] = value;
        let plan = plan(&world(&repo).await).await;
        let expected = (name == "isMergeQueueEnabled", name == "stack");
        assert_eq!((plan.has_queue, plan.is_stacked), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_plan_says_what_stops_the_merge() {
    let world = world(&proposal()).await;
    let mut pr = node(7);
    pr["isDraft"] = json!(true);
    pr["mergeStateStatus"] = json!("DRAFT");
    world.put(PAY, pr);

    let MergeState::Blocked { by, .. } = plan(&world).await.merge else {
        panic!("it can't be merged");
    };

    assert!(by.contains(&MergeBlock::Draft), "{by:?}");
}

/// A check may still appear for it.
#[tokio::test(start_paused = true)]
async fn a_pull_request_that_just_changed_is_not_called_clean() {
    let world = world(&proposal()).await;
    let mut pr = node(7);
    let check = run("Test", "COMPLETED", Some("SUCCESS"));
    *pr.pointer_mut(ROLLUP).expect("a field") = rollup(1, &json!([check]));
    pr["updatedAt"] = json!(jiff::Timestamp::now().to_string());
    world.put(PAY, pr);

    let clean = plan(&world).await.clean;

    let text = format!("{clean:?}");
    assert!(text.contains(&format!("{:?}", Gap::NotReadYet)), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_plan_is_about_one_commit_and_one_target() {
    // The user looks for what changed, and that isn't always a commit.
    let expected = "It changed on GitHub while this was read. cruisectl tries it again soon.";
    for (name, other) in [("headRefOid", "b2"), ("baseRefName", "next")] {
        let mut repo = proposal();
        repo["pullRequest"][name] = json!(other);
        let world = world(&repo).await;

        let why = look(&world).await.expect_err("two answers");

        assert_eq!(why.to_string(), expected, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn rules_that_nobody_can_read_are_not_taken_for_none() {
    let world = world(&proposal()).await;
    world.rules(json!([{"type": "pull_request", "parameters": 3}]));

    let clean = plan(&world).await.clean;

    let gap = Gap::SourceFailed("the rules of main".into());
    let text = format!("{clean:?}");
    assert!(text.contains(&format!("{gap:?}")), "{text}");
}
