//! What a branch asks for before a merge.

use super::*;

fn required(name: &str, app: Option<u64>) -> Value {
    json!({
        "type": "required_status_checks",
        "parameters": {"required_status_checks": [{"context": name, "integration_id": app}]},
    })
}

fn protection(checks: &[&str]) -> Value {
    json!({
        "requiredStatusCheckContexts": checks,
        "requiresCodeOwnerReviews": false,
        "requiresConversationResolution": false,
        "requiresSignatures": false,
    })
}

fn blocks(pr: &Pr) -> &[MergeBlock] {
    match &pr.merge {
        MergeState::Blocked { by, .. } => by,
        _ => &[],
    }
}

fn blocked(mut pr: Value) -> Value {
    pr["mergeStateStatus"] = json!("BLOCKED");
    pr
}

#[tokio::test(start_paused = true)]
async fn a_required_check_that_never_started_is_named() {
    let world = world(blocked(fine())).await;
    world.rules(json!([
        required("Deploy check", Some(15368)),
        required("Test", None)
    ]));

    let pr = only(world.fetch(&whole()).await);

    assert_eq!(unproven(&pr), [Gap::RequiredMissing("Deploy check".into())]);
    assert_eq!(
        blocks(&pr),
        [MergeBlock::CheckMissing("Deploy check".into())]
    );
    assert_eq!(pr.checks[0].need, Need::Required);
}

/// Another app can report a check of the same name.
#[tokio::test(start_paused = true)]
async fn a_check_of_the_wrong_app_is_not_the_required_one() {
    let world = world(fine()).await;
    world.rules(json!([required("Test", Some(77))]));

    let pr = only(world.fetch(&whole()).await);

    assert_eq!(unproven(&pr), [Gap::RequiredMissing("Test".into())]);
}

#[tokio::test(start_paused = true)]
async fn an_old_protection_counts_too() {
    let world = world(blocked(fine())).await;
    world.rules(json!([required("Test", None)]));
    let old = protection(&["Old check"]);
    world.edit(|shop| shop.protected.insert("main".into(), old));

    let pr = only(world.fetch(&whole()).await);

    assert_eq!(unproven(&pr), [Gap::RequiredMissing("Old check".into())]);
    assert_eq!(blocks(&pr), [MergeBlock::CheckMissing("Old check".into())]);
    assert_eq!(pr.checks[0].need, Need::Required);
}

#[tokio::test(start_paused = true)]
async fn what_a_rule_stops_is_named() {
    let rule = |more: &str| {
        let mut parameters = json!({
            "require_code_owner_review": false,
            "require_last_push_approval": false,
            "required_review_thread_resolution": false,
        });
        if parameters.get(more).is_some() {
            parameters[more] = json!(true);
        }
        json!([{"type": "pull_request", "parameters": parameters}])
    };
    let mut asked = blocked(fine());
    asked["reviewRequests"] = json!({"totalCount": 1, "nodes": [
        {"asCodeOwner": true, "requestedReviewer": person(103, "jonas")},
    ]});
    let mut approved = blocked(fine());
    approved["latestOpinionatedReviews"] = json!({"totalCount": 1, "nodes": [{
        "state": "APPROVED",
        "submittedAt": "2026-12-23T09:00:00Z",
        "body": "",
        "commit": {"oid": "a0"},
        "author": person(103, "jonas"),
    }]});
    let mut open = blocked(fine());
    open["reviewThreads"] = json!({"totalCount": 1, "nodes": [{"isResolved": false}]});
    let mut unsigned = blocked(fine());
    unsigned["whole"]["signatures"] = json!({"totalCount": 2, "nodes": [
        {"commit": {"signature": {"isValid": true}}},
        {"commit": {"signature": null}},
    ]});
    let signatures = json!([{"type": "required_signatures"}]);
    for (rules, pr, block) in [
        (
            rule("require_code_owner_review"),
            asked,
            MergeBlock::CodeOwnerMissing,
        ),
        (
            rule("require_last_push_approval"),
            approved,
            MergeBlock::LastPushNotApproved,
        ),
        (
            rule("required_review_thread_resolution"),
            open.clone(),
            MergeBlock::OpenThreads(1),
        ),
        (signatures, unsigned, MergeBlock::NotSigned),
        (rule("none"), open, MergeBlock::UnknownReason),
    ] {
        let world = world(pr).await;
        world.rules(rules);
        let pr = only(world.fetch(&whole()).await);
        assert_eq!(blocks(&pr), [block]);
    }
}

/// GitHub has no rules for the private repos of a free plan, and refuses to say so.
#[tokio::test(start_paused = true)]
async fn a_plan_without_rules_has_none() {
    let world = world(fine()).await;
    let words = "Upgrade to GitHub Pro or make this repository public to enable this feature.";
    let refusal = Reply::says(403, words).header("X-Accepted-GitHub-Permissions", "metadata=read");
    world
        .fake
        .on("GET", API, "/repos/shop/pay/rules/branches/main", refusal);

    let fetched = world.fetch(&whole()).await;

    assert_eq!(fetched.problems, [""; 0]);
    let pr = only(fetched);
    assert!(is_clean(&pr), "{:?}", pr.clean);
}

#[tokio::test(start_paused = true)]
async fn rules_that_can_not_be_read_are_unknown() {
    let world = world(fine()).await;
    let path = "/repos/shop/pay/rules/branches/main";
    world.fake.on("GET", API, path, Reply::says(500, "Oops"));

    let fetched = world.fetch(&whole()).await;

    let problem = "shop/pay: What `main` asks for before a merge couldn't be read. \
                   GitHub has a problem (error 500).";
    assert_eq!(fetched.problems, [problem]);
    let pr = only(fetched);
    assert_eq!(pr.checks[0].need, Need::Unknown);
    assert_eq!(unproven(&pr), [Gap::RequiredUnknown]);
}

/// Nobody can compare them with the checks.
#[tokio::test(start_paused = true)]
async fn rules_that_name_no_check_leave_a_doubt() {
    for kind in ["workflows", "code_scanning"] {
        let of = async |pr: Value| {
            let world = world(pr).await;
            world.rules(json!([{"type": kind, "parameters": {}}]));
            only(world.fetch(&whole()).await)
        };
        let pr = of(blocked(fine())).await;
        assert_eq!(unproven(&pr), [Gap::RequiredUnknown], "{kind}");
        // GitHub has weighed them itself.
        assert!(is_clean(&of(fine()).await), "{kind}");
    }
}

/// GitHub may wait for a check that nobody has told us about.
#[tokio::test(start_paused = true)]
async fn a_block_without_a_reason_is_a_doubt() {
    let pr = read(blocked(fine())).await;
    assert_eq!(blocks(&pr), [MergeBlock::UnknownReason]);
    assert_eq!(unproven(&pr), [Gap::RequiredUnknown]);

    // An approval has nothing to do with the checks.
    let mut waits = blocked(fine());
    waits["reviewDecision"] = json!("REVIEW_REQUIRED");
    let pr = read(waits.clone()).await;
    assert_eq!(blocks(&pr), [MergeBlock::ReviewMissing]);
    assert!(is_clean(&pr), "{:?}", pr.clean);

    // With a rule beside it that nobody knows, the approval may not be all.
    for (kind, is_proof) in [("brand_new_checks", false), ("deletion", true)] {
        let world = world(waits.clone()).await;
        world.rules(json!([{"type": kind}]));
        let pr = only(world.fetch(&whole()).await);
        assert_eq!(is_clean(&pr), is_proof, "{kind}: {:?}", pr.clean);
    }
}

/// They seldom change, and there are many pull requests.
#[tokio::test(start_paused = true)]
async fn rules_are_read_every_ten_minutes() {
    let world = World::new(&[PAY], &[7, 8]).await;
    world.fetch(&whole()).await;
    for _ in 0..8 {
        after(65).await;
        world.fetch(&next()).await;
    }
    assert_eq!(world.asked("Protection").len(), 1);

    after(100).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("Protection").len(), 2);
}
