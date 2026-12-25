//! What one pull request needs beyond the list: all of its checks, what was said,
//! and what its branch asks for.

use super::*;
use crate::domain::{
    CheckState, Cleanliness, Flaw, Gap, MergeBlock, MergeState, Need, RemarkId, Verdict,
};
use crate::github::prs::tests::{ROLLUP, rollup, run};

const PAY: &str = "shop/pay";

/// A finished check of the workflow `CI`.
fn check(name: &str, conclusion: &str) -> Value {
    run(name, "COMPLETED", Some(conclusion))
}

/// The usual pull request with these checks and nothing against it.
fn with_checks(checks: &[Value]) -> Value {
    let mut pr = node(7);
    let listed = &checks[..checks.len().min(100)];
    *pr.pointer_mut(ROLLUP).expect("a field") = rollup(checks.len(), &json!(listed));
    pr["whole"] = json!({"checks": checks});
    pr
}

fn fine() -> Value {
    with_checks(&[check("Test", "SUCCESS")])
}

/// The same with these lists, which only the question about one pull request reads.
fn with(lists: &Value) -> Value {
    let mut pr = fine();
    pr["whole"] = lists.clone();
    pr["whole"]["checks"] = Value::Null;
    pr
}

async fn world(pr: Value) -> World {
    let world = World::new(&[PAY], &[]).await;
    world.put(PAY, pr);
    world
}

/// The only pull request of an answer.
fn only(fetched: GitHubFetched) -> Pr {
    let mut prs = fetched.data.expect("data").prs;
    assert_eq!(prs.len(), 1);
    prs.remove(0)
}

async fn read(pr: Value) -> Pr {
    only(world(pr).await.fetch(&whole()).await)
}

fn is_clean(pr: &Pr) -> bool {
    pr.clean == Cleanliness::Clean(pr.head.clone())
}

fn flaws(pr: &Pr) -> &[Flaw] {
    match &pr.clean {
        Cleanliness::NotClean { flaws, .. } => flaws,
        _ => &[],
    }
}

/// What nobody knows, if nothing is wrong.
fn unproven(pr: &Pr) -> &[Gap] {
    match &pr.clean {
        Cleanliness::Unknown(gaps) => gaps,
        other => panic!("{other:?}"),
    }
}

fn person(id: u64, login: &str) -> Value {
    json!({"__typename": "User", "databaseId": id, "login": login})
}

fn robot() -> Value {
    json!({"__typename": "Bot", "databaseId": 900, "login": "review-robot"})
}

mod asked;
mod said;
mod when;

#[tokio::test(start_paused = true)]
async fn a_pull_request_with_every_proof_is_clean() {
    let pr = read(fine()).await;

    assert!(is_clean(&pr), "{:?}", pr.clean);
    assert_eq!(pr.checks[0].need, Need::Optional);
    assert_eq!(pr.remarks, Some(vec![]));
}

/// A check doesn't change the time of the last update.
#[tokio::test(start_paused = true)]
async fn a_finished_check_shows_although_updated_stays() {
    let world = world(with_checks(&[run("Test", "IN_PROGRESS", None)])).await;
    let first = only(world.fetch(&whole()).await);
    assert_eq!(unproven(&first), [Gap::StillRunning("Test".into())]);

    world.put(PAY, fine());
    after(65).await;
    let second = only(world.fetch(&next()).await);

    assert_eq!(second.updated, first.updated);
    assert_eq!(second.checks[0].state, CheckState::Passed);
    assert!(is_clean(&second), "{:?}", second.clean);
}

#[tokio::test(start_paused = true)]
async fn a_check_on_page_two_counts() {
    let many = |last: &str| {
        let mut checks: Vec<_> = (1..=130)
            .map(|id| {
                let mut check = check(&format!("Test {id}"), "SUCCESS");
                check["databaseId"] = json!(id);
                check
            })
            .collect();
        checks[129]["conclusion"] = json!(last);
        with_checks(&checks)
    };

    let failed = read(many("FAILURE")).await;
    assert_eq!(flaws(&failed), [Flaw::CheckFailed("Test 130".into())]);
    assert_eq!(failed.checks.len(), 130);

    let passed = read(many("SUCCESS")).await;
    assert!(is_clean(&passed), "{:?}", passed.clean);
}

/// GitHub leaves them out for a token that may not read them.
#[tokio::test(start_paused = true)]
async fn without_check_rights_nothing_is_clean() {
    let commit = "repository.pullRequest.newest.nodes.0.commit";
    for (field, gap) in [
        ("statusCheckRollup", Gap::ChecksNotReadable),
        ("checkSuites", Gap::SourceFailed("workflow runs".into())),
    ] {
        let world = world(fine()).await;
        let mut answer = world.edit(|shop| shop.answer_in_full(7));
        let newest = answer.pointer_mut("/repository/pullRequest/newest/nodes/0/commit");
        newest.expect("a commit")[field] = Value::Null;
        let path = format!("{commit}.{field}");
        let reply = Reply::graph(&answer, &[("FORBIDDEN", &path)]);
        world.edit(|shop| shop.whole = Some(reply));

        let pr = only(world.fetch(&whole()).await);

        assert!(unproven(&pr).contains(&gap), "{:?}", pr.clean);
    }
}

/// It has no check yet, so only the run itself tells of it.
#[tokio::test(start_paused = true)]
async fn a_workflow_that_waits_for_an_approval_is_no_proof() {
    let suite = |status: &str, conclusion: Option<&str>| {
        json!({
            "status": status,
            "conclusion": conclusion,
            "app": {"databaseId": 15368},
            "workflowRun": {
                "databaseId": 10,
                "runAttempt": 1,
                "event": "pull_request",
                "createdAt": "2026-12-23T10:00:00Z",
                "workflow": {"databaseId": 4, "name": "Deploy"},
            },
        })
    };
    let approval = || Gap::ApprovalPending("Deploy".into());
    for (status, conclusion, gap) in [
        ("COMPLETED", Some("ACTION_REQUIRED"), approval()),
        ("WAITING", None, approval()),
        ("QUEUED", None, Gap::StillRunning("Deploy".into())),
    ] {
        let pr = read(with(&json!({"suites": [suite(status, conclusion)]}))).await;
        assert_eq!(unproven(&pr), [gap], "{status}");
    }
    let failed = suite("COMPLETED", Some("STARTUP_FAILURE"));
    let pr = read(with(&json!({"suites": [failed]}))).await;
    assert_eq!(flaws(&pr), [Flaw::CheckFailed("Deploy".into())]);

    // Many apps open one for each commit and never say anything.
    let mut idle = suite("QUEUED", None);
    idle["workflowRun"] = Value::Null;
    let pr = read(with(&json!({"suites": [idle]}))).await;
    assert!(is_clean(&pr), "{:?}", pr.clean);
}

fn of_run(id: u64, run: u64, attempt: u32, conclusion: &str, minutes: (u32, u32)) -> Value {
    let mut check = check("Test", conclusion);
    check["databaseId"] = json!(id);
    check["startedAt"] = json!(format!("2026-12-23T10:{:02}:00Z", minutes.0));
    check["completedAt"] = json!(format!("2026-12-23T10:{:02}:00Z", minutes.1));
    check["checkSuite"]["workflowRun"]["databaseId"] = json!(run);
    check["checkSuite"]["workflowRun"]["runAttempt"] = json!(attempt);
    check
}

/// GitHub only names the newest attempt of a run. A job that began after another one
/// of its name had ended is surely the newer one.
#[tokio::test(start_paused = true)]
async fn a_job_that_ran_again_replaces_the_failure() {
    let old = of_run(1, 9, 2, "FAILURE", (0, 5));
    let again = read(with_checks(&[
        old.clone(),
        of_run(2, 9, 2, "SUCCESS", (7, 9)),
    ]))
    .await;
    assert!(is_clean(&again), "{:?}", again.clean);

    // Two jobs of a matrix can have the same name.
    let beside = read(with_checks(&[old, of_run(2, 9, 2, "SUCCESS", (3, 9))])).await;
    assert_eq!(flaws(&beside), [Flaw::CheckFailed("Test".into())]);
}

/// A run after a push replaces nothing, and one for another pull request neither.
#[tokio::test(start_paused = true)]
async fn a_newer_run_only_counts_for_its_own_pull_request() {
    let runs = [
        of_run(1, 9, 1, "FAILURE", (0, 5)),
        of_run(2, 10, 1, "SUCCESS", (7, 9)),
    ];
    let alone = read(with_checks(&runs)).await;
    assert!(is_clean(&alone), "{:?}", alone.clean);
    assert_eq!(alone.checks[0].pr, Some(7));

    let mut shared = with_checks(&runs);
    shared["whole"] = json!({"othersOnBranch": 1});
    assert!(!is_clean(&read(shared).await));

    let pushed = runs.map(|mut run| {
        run["checkSuite"]["workflowRun"]["event"] = json!("push");
        run
    });
    let pushed = read(with_checks(&pushed)).await;
    assert_eq!(pushed.checks[0].pr, None);
    assert!(!is_clean(&pushed));
}

#[tokio::test(start_paused = true)]
async fn changes_of_the_checks_are_for_the_user_to_judge() {
    let file = |path: &str, change: &str| json!({"path": path, "changeType": change});
    let files = json!([
        file("src/webhook.rs", "MODIFIED"),
        file(".github/workflows/ci.yml", "MODIFIED"),
    ]);
    let pr = read(with(&json!({"files": files}))).await;
    let changed = |path: &str| Gap::ChecksChanged(path.into());
    assert_eq!(unproven(&pr), [changed(".github/workflows/ci.yml")]);

    // One that moved away is no less gone, and only this answer has its old place.
    let world = world(with(&json!({"files": [file("old/ci.yml", "RENAMED")]}))).await;
    let files = json!([
        {"filename": "old/ci.yml", "previous_filename": ".github/workflows/ci.yml"},
    ]);
    let path = "/repos/shop/pay/pulls/7/files";
    world.fake.edit(|github| github.put(path, files));
    let pr = only(world.fetch(&whole()).await);
    assert_eq!(unproven(&pr), [changed(".github/workflows/ci.yml")]);
}

/// Otherwise the lists would be about two commits.
#[tokio::test(start_paused = true)]
async fn a_push_between_two_pages_makes_it_unread() {
    let checks: Vec<_> = (1..=130)
        .map(|id| check(&format!("Test {id}"), "SUCCESS"))
        .collect();
    let world = world(with_checks(&checks)).await;
    world.edit(|shop| shop.pushes_after_a_page = true);

    let pr = only(world.fetch(&whole()).await);

    assert_eq!(unproven(&pr)[0], Gap::NotReadYet);
}
