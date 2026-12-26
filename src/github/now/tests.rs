use std::mem::take;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::domain::{
    Cleanliness, Flaw, Gap, MergeBlock, MergeState, Pr, PrId, PrState, RemarkId, cleanliness,
};
use crate::github::fake::{Reply, date};
use crate::github::prs::tests::{ROLLUP, rollup, run};
use crate::github::repos::tests::{World, node, whole};
use crate::github::tests::pass;
use crate::ports::{GitHub, GitHubAsk, LoginProblem, PortError};

const PAY: &str = "shop/pay";

fn id(number: u32) -> PrId {
    PrId {
        repo: PAY.into(),
        number,
    }
}

/// With a check that passed, and nothing against it.
fn fine() -> Value {
    let mut pr = node(7);
    let check = run("Test", "COMPLETED", Some("SUCCESS"));
    *pr.pointer_mut(ROLLUP).expect("a field") = rollup(1, &json!([check]));
    pr
}

async fn world(pr: Value) -> World {
    let world = World::new(&[PAY, "shop/web"], &[]).await;
    world.put(PAY, pr);
    world
}

async fn read(world: &World) -> Pr {
    let read = world.cloud.pr(&id(7)).await;
    read.expect("an answer").expect("a pull request")
}

#[tokio::test(start_paused = true)]
async fn one_is_read_in_full_without_any_list() {
    let world = world(fine()).await;

    let pr = read(&world).await;

    assert_eq!(pr.id, id(7));
    assert_eq!(pr.clean, Cleanliness::Clean(pr.head.clone()));
    assert_eq!(world.asked("WholePr"), [PAY]);
    for list in ["OpenPrs", "OnePr"] {
        assert_eq!(world.asked(list), [""; 0], "{list}");
    }
    let seen = world.fake.seen();
    let is_list = |path: &str| path == "/notifications" || path.contains("/actions/");
    let lists = seen.iter().filter(|seen| is_list(seen.url.path()));
    assert_eq!(lists.count(), 0);
}

/// It isn't in the list of the open ones, and its branch may be gone.
#[tokio::test(start_paused = true)]
async fn one_that_is_closed_or_merged_is_read_too() {
    let at = Timestamp::UNIX_EPOCH;
    for (state, field, expected) in [
        ("MERGED", "mergedAt", PrState::Merged(at)),
        ("CLOSED", "closedAt", PrState::Closed(at)),
    ] {
        let mut pr = fine();
        pr["state"] = json!(state);
        pr[field] = json!(at.to_string());
        assert_eq!(read(&world(pr).await).await.state, expected);
    }
}

/// The lists have their own rhythm, and the engine relies on it.
#[tokio::test(start_paused = true)]
async fn a_look_at_one_leaves_the_lists_alone() {
    let world = world(fine()).await;
    world.fetch(&whole()).await;
    let lists = world.asked("OpenPrs").len();
    let mut pr = fine();
    pr["title"] = json!("Another title");
    world.put(PAY, pr);

    tokio::time::sleep(Duration::from_secs(20)).await;
    assert_eq!(read(&world).await.title, "Another title");
    let ask = GitHubAsk {
        whole: false,
        ..whole()
    };

    assert_eq!(world.fetch(&ask).await.data, None, "it isn't time yet");
    assert_eq!(world.asked("OpenPrs").len(), lists);
}

/// GitHub starts it after the last look, and it has no job yet.
#[tokio::test(start_paused = true)]
async fn a_run_without_a_job_is_seen_at_once() {
    let world = world(fine()).await;
    assert!(matches!(read(&world).await.clean, Cleanliness::Clean(_)));
    let mut pr = fine();
    pr["whole"]["suites"] = json!([{
        "status": "QUEUED",
        "conclusion": null,
        "app": {"databaseId": 15368},
        "workflowRun": {
            "databaseId": 5,
            "runAttempt": 1,
            "createdAt": "2026-12-23T10:00:00Z",
            "event": "push",
            "workflow": {"databaseId": 6, "name": "Slow"},
        },
    }]);
    world.put(PAY, pr);

    let clean = read(&world).await.clean;

    let expected = Cleanliness::Unknown(vec![Gap::StillRunning("Slow".into())]);
    assert_eq!(clean, expected);
}

/// The rules are known only after the pull request, whose target they belong to.
/// The loop judges by what is behind the answer, and must not find it clean where the user
/// is told that nobody knows.
#[tokio::test(start_paused = true)]
async fn the_evidence_says_the_same_as_the_answer() {
    let mut failed = fine();
    let check = run("Test", "COMPLETED", Some("FAILURE"));
    *failed.pointer_mut(ROLLUP).expect("a field") = rollup(1, &json!([check]));
    let mut conflict = fine();
    conflict["mergeable"] = json!("CONFLICTING");
    let mut new = fine();
    new["updatedAt"] = json!(Timestamp::now().to_string());
    let without_rules = world(fine()).await;
    without_rules.rules(json!([{"type": "pull_request", "parameters": 3}]));
    let mut clean = 0;
    for world in [
        world(fine()).await,
        world(failed).await,
        world(conflict).await,
        world(new).await,
        without_rules,
    ] {
        let read = world.cloud.pr_with_evidence(&id(7)).await;
        let (pr, evidence) = read.expect("an answer").expect("a pull request");
        assert_eq!(evidence.head, pr.head);
        assert_eq!(cleanliness(&evidence), pr.clean);
        clean += usize::from(matches!(pr.clean, Cleanliness::Clean(_)));
    }
    assert_eq!(clean, 1, "only the first one is clean");
}

#[tokio::test(start_paused = true)]
async fn commits_without_a_signature_count_if_the_target_asks_for_them() {
    let mut pr = fine();
    pr["mergeStateStatus"] = json!("BLOCKED");
    pr["whole"]["signatures"] = json!({"totalCount": 1, "nodes": [
        {"commit": {"signature": null}},
    ]});
    for (rules, expected) in [
        (
            json!([{"type": "required_signatures"}]),
            MergeBlock::NotSigned,
        ),
        (json!([]), MergeBlock::UnknownReason),
    ] {
        let world = world(pr.clone()).await;
        world.rules(rules);
        let MergeState::Blocked { by, .. } = read(&world).await.merge else {
            panic!("it is blocked");
        };
        assert_eq!(by, [expected]);
    }
}

#[tokio::test(start_paused = true)]
async fn without_the_rules_nothing_is_called_clean() {
    let world = world(fine()).await;
    world.rules(json!([{"type": "pull_request", "parameters": 3}]));

    let clean = read(&world).await.clean;

    let Cleanliness::Unknown(gaps) = clean else {
        panic!("{clean:?}");
    };
    let gap = Gap::SourceFailed("the rules of main".into());
    assert!(gaps.contains(&gap), "{gaps:?}");
}

/// Nothing else would work either, so it isn't only about the rules.
#[tokio::test(start_paused = true)]
async fn a_login_that_ends_while_it_reads_is_an_error() {
    let world = world(fine()).await;
    world.fake.edit(|github| {
        let refusal = |_: &Value| Reply::says(401, "Bad credentials");
        *github = take(github).answers("Protection", refusal);
    });

    let read = world.cloud.pr(&id(7)).await;

    assert!(matches!(read, Err(PortError::Login { .. })), "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn whoever_the_settings_call_an_ai_counts_as_one() {
    let helper = json!({"__typename": "User", "databaseId": 104, "login": "helper"});
    let mut pr = fine();
    pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [{"requestedReviewer": helper}]});
    pr["whole"]["comments"] = json!([{
        "id": "1",
        "author": helper,
        "createdAt": "2026-12-23T08:00:00Z",
        "body": "Why not `backoff()`?",
        "isCopilotCodeReview": false,
        "state": "SUBMITTED",
    }]);
    let world = world(pr).await;
    let repos = vec![PAY.into()];
    world.cloud.watch(repos, vec!["helper".into()]);

    let Cleanliness::NotClean { flaws, gaps } = read(&world).await.clean else {
        panic!("a remark is open");
    };

    assert_eq!(flaws, [Flaw::OpenAiRemark(RemarkId("1".into()))]);
    assert!(gaps.contains(&Gap::AiReviewPending("helper".into())));
}

/// GitHub refuses the whole question if it asks for the name of a team.
#[tokio::test(start_paused = true)]
async fn a_token_that_may_not_read_teams_reads_the_rest() {
    let world = World::without_teams(&[PAY], &[7]).await;
    assert_eq!(read(&world).await.id, id(7));
}

/// Each page alone would be in time.
#[tokio::test(start_paused = true)]
async fn a_slow_github_does_not_hold_up_whoever_asks_for_long() {
    let mut pr = fine();
    let passed = |n: usize| run(&format!("Test {n}"), "COMPLETED", Some("SUCCESS"));
    let checks: Vec<_> = (0..900).map(passed).collect();
    pr["whole"]["checks"] = json!(checks);
    let world = world(pr).await;
    world.takes_for_a_page(Duration::from_secs(19));
    let start = Instant::now();

    let read = world.cloud.pr(&id(7)).await;

    assert!(read.is_err(), "{read:?}");
    assert!(start.elapsed() <= Duration::from_secs(90));
}

/// A check may still appear for it.
#[tokio::test(start_paused = true)]
async fn one_that_just_changed_is_not_called_clean() {
    let mut pr = fine();
    pr["updatedAt"] = json!(Timestamp::now().to_string());

    let clean = read(&world(pr).await).await.clean;

    assert_eq!(clean, Cleanliness::Unknown(vec![Gap::NotReadYet]));
}

/// After that, an answer of GitHub is too old to tell the time.
const A_MINUTE: u64 = 61;
const NO_RULE: &str = r#"{"repository": {"ref": {"refUpdateRule": null}}}"#;

/// The checks are as old as the answer that has them, and the rules come after it.
#[tokio::test(start_paused = true)]
async fn slow_rules_do_not_use_up_the_minute_after_a_push() {
    let time = Timestamp::now();
    let mut pr = fine();
    pr["updatedAt"] = json!((time - SignedDuration::from_secs(58)).to_string());
    let world = world(pr).await;
    let later = date(time + SignedDuration::from_secs(4));
    world.fake.edit(|github| {
        github.time = Some(time);
        let rule: Value = serde_json::from_str(NO_RULE).expect("JSON");
        let slow = move |_: &Value| Reply::graph(&rule, &[]).header("Date", &later);
        *github = take(github).answers("Protection", slow);
    });

    let clean = read(&world).await.clean;

    assert_eq!(clean, Cleanliness::Unknown(vec![Gap::NotReadYet]));
}

/// It can have many pages, and its checks are as old as the first question.
#[tokio::test(start_paused = true)]
async fn a_slow_pull_request_does_not_use_up_the_minute_after_a_push() {
    let time = Timestamp::now();
    let mut pr = fine();
    pr["updatedAt"] = json!((time - SignedDuration::from_secs(58)).to_string());
    let world = world(pr).await;
    world.fake.edit(|github| github.time = Some(time));
    let later = date(time + SignedDuration::from_secs(9));
    let answer = Reply::graph(&world.answer_in_full(7), &[]).header("Date", &later);
    world.answers_in_full(answer);
    pass(A_MINUTE);

    let clean = read(&world).await.clean;

    assert_eq!(clean, Cleanliness::Unknown(vec![Gap::NotReadYet]));
}

/// Ours can be fast, and then the minute would be over at once.
#[tokio::test(start_paused = true)]
async fn the_minute_after_a_push_goes_by_the_clock_of_github() {
    let time = Timestamp::now() - SignedDuration::from_mins(2);
    for (seconds, is_early) in [(5, true), (58, true), (62, false)] {
        let mut pr = fine();
        pr["updatedAt"] = json!((time - SignedDuration::from_secs(seconds)).to_string());
        let world = world(pr).await;
        world.fake.edit(|github| github.time = Some(time));
        pass(A_MINUTE);

        let pr = read(&world).await;

        let is_clean = pr.clean == Cleanliness::Clean(pr.head.clone());
        assert_eq!(is_clean, !is_early, "after {seconds} s: {:?}", pr.clean);
    }
}

#[tokio::test(start_paused = true)]
async fn if_github_tells_no_time_nothing_is_called_clean() {
    let world = world(fine()).await;
    world.fake.edit(|github| github.time = None);
    pass(A_MINUTE);

    let clean = read(&world).await.clean;

    assert_eq!(clean, Cleanliness::Unknown(vec![Gap::NotReadYet]));
}

/// Whoever asks may only take the first for a pull request that is gone.
#[tokio::test(start_paused = true)]
async fn one_that_is_gone_is_told_from_one_that_nobody_could_read() {
    let world = world(fine()).await;
    assert_eq!(world.cloud.pr(&id(8)).await, Ok(None));

    let path = "repository.pullRequest";
    let nothing = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequest": null,
    }});
    for reply in [
        Reply::says(500, "Oops"),
        Reply::graph(&nothing, &[("FORBIDDEN", path)]),
        Reply::graph(&nothing, &[]),
        Reply::graph(&json!({"repository": null}), &[("NOT_FOUND", "repository")]),
        // Only something inside it is missing.
        Reply::graph(
            &nothing,
            &[("NOT_FOUND", &format!("{path}.comments.nodes.3"))],
        ),
    ] {
        world.answers_in_full(reply);
        let read = world.cloud.pr(&id(7)).await;
        assert!(read.is_err(), "{read:?}");
    }
    world.answers_in_full(Reply::says(401, "Bad credentials"));
    let read = world.cloud.pr(&id(7)).await;
    let is_login = |error: &PortError| {
        let problem = LoginProblem::Rejected;
        matches!(error, PortError::Login { problem: now, .. } if *now == problem)
    };
    assert!(read.as_ref().is_err_and(is_login), "{read:?}");
}

/// Such a name comes from the settings, and nobody has asked GitHub then.
#[tokio::test(start_paused = true)]
async fn one_of_a_repo_without_an_owner_is_not_gone() {
    let world = world(fine()).await;
    let id = PrId {
        repo: "pay".into(),
        number: 7,
    };

    let read = world.cloud.pr(&id).await;

    let expected = PortError::Refused("This repo has no owner.".into());
    assert_eq!(read, Err(expected));
}

/// The pages of two commits would make one that never was.
#[tokio::test(start_paused = true)]
async fn a_push_between_two_pages_is_an_error() {
    let mut pr = fine();
    let passed = |n: usize| run(&format!("Test {n}"), "COMPLETED", Some("SUCCESS"));
    let checks: Vec<_> = (0..150).map(passed).collect();
    pr["whole"]["checks"] = json!(checks);
    let world = world(pr).await;
    world.pushes_after_a_page();

    let read = world.cloud.pr(&id(7)).await;

    assert!(matches!(read, Err(PortError::Refused(_))), "{read:?}");
}
