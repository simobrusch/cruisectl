//! What a pull request of GitHub becomes.

use serde_json::{Value, json};

use crate::domain::{
    AiReview, Check, CheckState, Cleanliness, Flaw, Gap, Link, MergeBlock, MergeState, Need,
    Person, Pr, PrState, Review, Sha, StoryKey, Verdict,
};
use crate::github::fake::Reply;
use crate::github::repos::tests::{World, node, whole};

const PAY: &str = "shop/pay";

fn person(id: &str, name: &str) -> Person {
    let (id, name) = (id.into(), name.into());
    Person { id, name }
}

/// The only pull request of a repo, after these changes to the usual one.
async fn read(changes: &[(&str, Value)]) -> Pr {
    let mut pr = node(7);
    for (path, value) in changes {
        *pr.pointer_mut(path).expect("a field") = value.clone();
    }
    of_world(&World::new(&[PAY], &[]).await, pr).await
}

async fn of_world(world: &World, pr: Value) -> Pr {
    world.put(PAY, pr);
    let fetched = world.fetch(&whole()).await;
    let mut prs = fetched.data.expect("data").prs;
    assert_eq!(prs.len(), 1);
    prs.remove(0)
}

fn gaps(pr: &Pr) -> &[Gap] {
    match &pr.clean {
        Cleanliness::Unknown(gaps) => gaps,
        other => panic!("{other:?}"),
    }
}

fn key(key: &str) -> StoryKey {
    StoryKey(key.into())
}

/// The checks as GitHub gives them.
pub(crate) fn rollup(total: usize, nodes: &Value) -> Value {
    let state = summary(nodes);
    json!({"state": state, "contexts": {"totalCount": total, "nodes": nodes}})
}

/// How GitHub sums up all checks of a commit.
pub(crate) fn summary(checks: &Value) -> &'static str {
    let is = |field: &str, value: &str| {
        let mut checks = checks.as_array().into_iter().flatten();
        checks.any(|check| check[field] == value)
    };
    if is("conclusion", "FAILURE") || is("state", "FAILURE") {
        "FAILURE"
    } else if is("status", "IN_PROGRESS") || is("status", "QUEUED") || is("state", "PENDING") {
        "PENDING"
    } else {
        "SUCCESS"
    }
}

pub(crate) const ROLLUP: &str = "/commits/nodes/0/commit/statusCheckRollup";

pub(crate) fn run(name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "__typename": "CheckRun",
        "databaseId": 55,
        "name": name,
        "status": status,
        "conclusion": conclusion,
        "startedAt": "2026-12-23T10:00:00Z",
        "detailsUrl": "https://github.com/shop/pay/actions/runs/9/job/55",
        "checkSuite": {
            "app": {"databaseId": 15368},
            "workflowRun": {
                "databaseId": 9,
                "runAttempt": 1,
                "event": "pull_request",
                "workflow": {"databaseId": 3, "name": "CI"},
            },
        },
    })
}

#[tokio::test(start_paused = true)]
async fn the_facts_of_a_pull_request_are_read() {
    let pr = read(&[
        ("/title", json!("PAY-142 Retry failed webhooks")),
        ("/body", json!("Goes with PAY-133 and UTF-8.")),
        ("/headRefName", json!("feat/PAY-142-retry")),
        ("/isDraft", json!(true)),
    ])
    .await;

    assert_eq!(pr.id.to_string(), "shop/pay#7");
    assert_eq!(pr.url, "https://github.com/shop/pay/pull/7");
    assert_eq!(pr.title, "PAY-142 Retry failed webhooks");
    assert_eq!(
        (pr.branch.as_str(), pr.base.as_str()),
        ("feat/PAY-142-retry", "main")
    );
    assert_eq!(pr.head, Sha("a1".into()));
    assert_eq!(pr.author, person("102", "lena"));
    assert!(pr.draft);
    assert_eq!(pr.state, PrState::Open);
    assert_eq!(pr.updated.to_string(), "2026-12-23T10:00:00Z");
    // The engine knows the stories and decides.
    assert_eq!((pr.link, pr.story), (Link::None, None));
    assert_eq!(pr.also, ["PAY-142", "PAY-133", "UTF-8"].map(key));
    assert_eq!(pr.remarks, Some(vec![]));
}

#[tokio::test(start_paused = true)]
async fn an_account_that_is_gone_is_called_ghost() {
    assert_eq!(read(&[("/author", Value::Null)]).await.author.name, "ghost");
}

/// Its branch says nothing about ours of the same name.
#[tokio::test(start_paused = true)]
async fn the_branch_of_a_fork_has_its_owner() {
    let of = async |owner: Value| {
        let changes = [
            ("/headRefName", json!("PAY-142-retry")),
            ("/isCrossRepository", json!(true)),
            ("/headRepositoryOwner", owner),
        ];
        read(&changes).await
    };
    let pr = of(json!({"login": "lena-12"})).await;
    assert_eq!(pr.branch, "lena-12:PAY-142-retry");
    assert_eq!(pr.also, [key("PAY-142")], "the owner names no story");
    assert_eq!(of(Value::Null).await.branch, "unknown:PAY-142-retry");
}

/// A terminal would obey them.
#[tokio::test(start_paused = true)]
async fn codes_in_a_title_are_left_out() {
    let pr = read(&[("/title", json!("Fix \u{1b}[31mthe\u{202e} webhook"))]).await;
    assert!(!pr.title.contains(['\u{1b}', '\u{202e}']), "{:?}", pr.title);
}

#[tokio::test(start_paused = true)]
async fn the_state_has_its_time() {
    let at = "2026-12-23T12:00:00Z";
    let time = at.parse().expect("a time");
    let world = World::new(&[PAY], &[]).await;
    for (state, field, expected) in [
        ("MERGED", "mergedAt", PrState::Merged(time)),
        ("CLOSED", "closedAt", PrState::Closed(time)),
    ] {
        let mut pr = node(7);
        pr["state"] = json!(state);
        pr[field] = json!(at);
        world.put(PAY, pr);
        let ask = crate::ports::GitHubAsk {
            changed: vec![crate::domain::PrId {
                repo: PAY.into(),
                number: 7,
            }],
            ..whole()
        };
        let data = world.fetch(&ask).await.data.expect("data");
        assert_eq!(data.prs[0].state, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_keeps_its_run_and_its_state() {
    let status = json!({
        "__typename": "StatusContext",
        "context": "coverage",
        "state": "PENDING",
        "targetUrl": "https://coverage.example.com/1",
        "createdAt": "2026-12-23T10:05:00Z",
    });
    let checks = json!([run("Test", "COMPLETED", Some("SUCCESS")), status]);
    let pr = read(&[(ROLLUP, rollup(2, &checks))]).await;

    let test = Check {
        name: "Test".into(),
        workflow: Some("CI".into()),
        workflow_id: Some(3),
        event: Some("pull_request".into()),
        pr: Some(7),
        app: Some(15368),
        run: Some(9),
        attempt: Some(1),
        state: CheckState::Passed,
        need: Need::Optional,
        job: Some(55),
        url: Some("https://github.com/shop/pay/actions/runs/9/job/55".into()),
        at: Some("2026-12-23T10:00:00Z".parse().expect("a time")),
    };
    assert_eq!(pr.checks[0], test);
    let coverage = &pr.checks[1];
    assert_eq!(
        (coverage.name.as_str(), coverage.state),
        ("coverage", CheckState::Running)
    );
    assert_eq!((coverage.run, coverage.job), (None, None));
}

#[tokio::test(start_paused = true)]
async fn every_state_of_a_check_is_known() {
    use CheckState as S;
    let runs = [
        ("QUEUED", None, S::Waiting),
        ("PENDING", None, S::Waiting),
        ("REQUESTED", None, S::Waiting),
        ("WAITING", None, S::AwaitingApproval),
        ("IN_PROGRESS", None, S::Running),
        ("COMPLETED", Some("SUCCESS"), S::Passed),
        ("COMPLETED", Some("FAILURE"), S::Failed),
        ("COMPLETED", Some("NEUTRAL"), S::Neutral),
        ("COMPLETED", Some("SKIPPED"), S::Skipped),
        ("COMPLETED", Some("CANCELLED"), S::Cancelled),
        ("COMPLETED", Some("TIMED_OUT"), S::TimedOut),
        ("COMPLETED", Some("ACTION_REQUIRED"), S::ActionRequired),
        ("COMPLETED", Some("STARTUP_FAILURE"), S::StartupFailure),
        ("COMPLETED", Some("STALE"), S::Stale),
        ("COMPLETED", Some("SOMETHING_NEW"), S::Other),
        ("COMPLETED", None, S::Other),
        ("SOMETHING_NEW", None, S::Other),
    ];
    let nodes = runs.map(|(status, conclusion, _)| run("Test", status, conclusion));
    let pr = read(&[(ROLLUP, rollup(runs.len(), &json!(nodes)))]).await;

    let states: Vec<_> = pr.checks.iter().map(|check| check.state).collect();
    assert_eq!(states, runs.map(|(_, _, state)| state));
}

/// Our "clean" needs proof that no list has, so it's never said here.
#[tokio::test(start_paused = true)]
async fn a_pull_request_from_a_list_is_never_clean() {
    let checks = json!([run("Test", "COMPLETED", Some("SUCCESS"))]);
    let world = World::new(&[PAY], &[]).await;
    world.gives_only_lists();
    let mut pr = node(7);
    *pr.pointer_mut(ROLLUP).expect("a field") = rollup(1, &checks);
    let pr = of_world(&world, pr).await;

    assert_eq!(gaps(&pr)[0], Gap::NotReadYet);
    assert_eq!(pr.remarks, None, "nobody has read them");
    assert!(!gaps(&pr).contains(&Gap::NoCheckRan));
    assert_eq!(pr.merge, MergeState::Ready, "GitHub would merge it");
}

/// This is all that tells it from a pull request whose checks nobody knows.
#[tokio::test(start_paused = true)]
async fn a_commit_without_any_check_is_known_to_have_none() {
    for none in [json!(null), rollup(0, &json!([]))] {
        let pr = read(&[(ROLLUP, none)]).await;

        assert_eq!(pr.checks, []);
        assert!(gaps(&pr).contains(&Gap::NoCheckRan), "{:?}", pr.clean);
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_wrong_is_said_already() {
    let checks = json!([run("Test", "COMPLETED", Some("FAILURE"))]);
    let pr = read(&[
        (ROLLUP, rollup(1, &checks)),
        ("/mergeable", json!("CONFLICTING")),
        ("/mergeStateStatus", json!("DIRTY")),
    ])
    .await;

    let Cleanliness::NotClean { flaws, .. } = pr.clean else {
        panic!("{:?}", pr.clean);
    };
    assert_eq!(flaws, [Flaw::Conflict, Flaw::CheckFailed("Test".into())]);
    assert!(
        matches!(pr.merge, MergeState::Blocked { by, .. } if by.contains(&MergeBlock::Conflict))
    );
}

/// A fine-grained token gets no checks, which looks like none at first sight.
#[tokio::test(start_paused = true)]
async fn checks_that_can_not_be_read_are_no_empty_list() {
    let world = World::new(&[PAY], &[]).await;
    let prs = json!({
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [node(7), node(8)],
    });
    let data = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": prs,
    }});
    let path = "repository.pullRequests.nodes.1.commits.nodes.0.commit.statusCheckRollup";
    world.breaks(PAY, Reply::graph(&data, &[("FORBIDDEN", path)]));

    let fetched = world.fetch(&whole()).await;

    let prs = fetched.data.expect("data").prs;
    assert!(!gaps(&prs[0]).contains(&Gap::ChecksNotReadable));
    assert!(gaps(&prs[1]).contains(&Gap::ChecksNotReadable));
    assert!(!gaps(&prs[1]).contains(&Gap::NoCheckRan));
    assert_eq!(fetched.problems, [""; 0], "it was said at the login");
}

#[tokio::test(start_paused = true)]
async fn more_checks_than_one_page_are_a_gap() {
    let checks = json!([run("Test", "COMPLETED", Some("SUCCESS"))]);
    let pr = read(&[(ROLLUP, rollup(130, &checks))]).await;

    let more = Gap::MoreThanWeRead("checks".into());
    assert!(gaps(&pr).contains(&more));
    let pr = read(&[(ROLLUP, rollup(130, &json!([])))]).await;
    assert!(!gaps(&pr).contains(&Gap::NoCheckRan));
}

/// Somebody pushed while GitHub was answering.
#[tokio::test(start_paused = true)]
async fn checks_of_another_commit_do_not_count() {
    let checks = json!([run("Test", "COMPLETED", Some("SUCCESS"))]);
    let pr = read(&[
        (ROLLUP, rollup(1, &checks)),
        ("/commits/nodes/0/commit/oid", json!("b2")),
    ])
    .await;

    assert_eq!(pr.checks, []);
    let failed = Gap::SourceFailed("the checks".into());
    assert!(gaps(&pr).contains(&failed));
    assert!(!gaps(&pr).contains(&Gap::NoCheckRan));
}

/// GitHub calls it `CLEAN` also for somebody who may only read.
#[tokio::test(start_paused = true)]
async fn whoever_may_only_read_can_not_merge() {
    let world = World::new(&[PAY], &[]).await;
    let data = json!({"repository": {
        "viewerPermission": "READ",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [node(7)],
        },
    }});
    world.breaks(PAY, Reply::graph(&data, &[]));

    let prs = world.fetch(&whole()).await.data.expect("data").prs;

    let MergeState::Blocked { by, .. } = &prs[0].merge else {
        panic!("{:?}", prs[0].merge);
    };
    assert_eq!(*by, [MergeBlock::NoRight]);
}

#[tokio::test(start_paused = true)]
async fn a_reason_that_github_keeps_to_itself_is_unknown() {
    let pr = read(&[("/mergeStateStatus", json!("BLOCKED"))]).await;
    assert!(
        matches!(pr.merge, MergeState::Blocked { by, .. } if by == [MergeBlock::UnknownReason])
    );

    let pr = read(&[
        ("/mergeStateStatus", json!("BLOCKED")),
        ("/reviewDecision", json!("REVIEW_REQUIRED")),
    ])
    .await;
    assert!(
        matches!(pr.merge, MergeState::Blocked { by, .. } if by == [MergeBlock::ReviewMissing])
    );

    let pr = read(&[
        ("/isInMergeQueue", json!(true)),
        ("/isMergeQueueEnabled", json!(true)),
    ])
    .await;
    assert!(matches!(pr.merge, MergeState::Blocked { by, .. } if by == [MergeBlock::InQueue]));

    let pr = read(&[
        ("/mergeStateStatus", json!("UNKNOWN")),
        ("/mergeable", json!("UNKNOWN")),
    ])
    .await;
    assert_eq!(pr.merge, MergeState::Unknown(vec![Gap::MergeStatePending]));
}

#[tokio::test(start_paused = true)]
async fn who_reviewed_and_who_was_asked_is_read() {
    let asked = json!({"totalCount": 3, "nodes": [
        {"requestedReviewer": {"__typename": "User", "databaseId": 103, "login": "jonas"}},
        {"requestedReviewer": {"__typename": "Team", "databaseId": 5, "slug": "backend"}},
        {"requestedReviewer": null},
    ]});
    let review = |state: &str, author: Value, body: &str| {
        json!({
            "state": state,
            "submittedAt": "2026-12-23T09:00:00Z",
            "body": body,
            "commit": {"oid": "a0"},
            "author": author,
        })
    };
    let user =
        |id: u64, login: &str| json!({"__typename": "User", "databaseId": id, "login": login});
    let bot = json!({"__typename": "Bot", "databaseId": 900, "login": "review-robot"});
    let given = json!({"totalCount": 3, "nodes": [
        review("CHANGES_REQUESTED", user(103, "jonas"), "Please look again."),
        review("APPROVED", user(101, "alex"), ""),
        review("CHANGES_REQUESTED", bot, "\n## Two problems\nMore."),
    ]});
    let pr = read(&[
        ("/reviewRequests", asked),
        ("/latestOpinionatedReviews", given),
    ])
    .await;

    let waiting = |person, is_team| Review {
        person,
        is_team,
        verdict: Verdict::Waiting,
        asked: None,
        commit: None,
        ai: None,
    };
    let given = |person, verdict, ai| Review {
        verdict,
        asked: Some("2026-12-23T09:00:00Z".parse().expect("a time")),
        commit: Some(Sha("a0".into())),
        ai,
        ..waiting(person, false)
    };
    let words = AiReview {
        effort: None,
        first_line: "## Two problems".into(),
    };
    let expected = [
        waiting(person("103", "jonas"), false),
        waiting(person("5", "backend"), true),
        given(person("101", "alex"), Verdict::Approved, None),
        given(
            person("900", "review-robot"),
            Verdict::ChangesRequested,
            Some(words),
        ),
    ];
    assert_eq!(
        pr.reviewers, expected,
        "who is asked again counts as waiting"
    );
    let unread = Gap::SourceFailed("all reviewers".into());
    assert!(gaps(&pr).contains(&unread));
}

#[tokio::test(start_paused = true)]
async fn an_ai_that_has_not_reviewed_yet_is_waited_for() {
    let asked = json!({"totalCount": 2, "nodes": [
        {"requestedReviewer": {"__typename": "Bot", "databaseId": 900, "login": "review-robot"}},
        {"requestedReviewer": {"__typename": "User", "databaseId": 104, "login": "Helper"}},
    ]});
    let world = World::new(&[PAY], &[]).await;
    // It counts as a person on GitHub, and the settings say what it is.
    world
        .cloud
        .watch(vec![PAY.into()], vec!["helper[bot]".into()]);
    let mut pr = node(7);
    pr["reviewRequests"] = asked;

    let pr = of_world(&world, pr).await;

    let Cleanliness::Unknown(gaps) = pr.clean else {
        panic!("{:?}", pr.clean);
    };
    for name in ["review-robot", "Helper"] {
        assert!(
            gaps.contains(&Gap::AiReviewPending(name.into())),
            "{gaps:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn open_threads_are_counted_or_unknown() {
    let threads = |total: u32, resolved: &[bool]| {
        let nodes: Vec<_> = resolved
            .iter()
            .map(|is| json!({"isResolved": is}))
            .collect();
        json!({"totalCount": total, "nodes": nodes})
    };
    let some = read(&[("/reviewThreads", threads(3, &[false, true, false]))]).await;
    assert_eq!(some.open_threads, Some(2));
    let many = read(&[("/reviewThreads", threads(130, &[true, true]))]).await;
    assert_eq!(many.open_threads, None);
}

#[tokio::test(start_paused = true)]
async fn a_text_full_of_keys_is_not_kept_whole() {
    let keys: Vec<_> = (1..5_000).map(|number| format!("AB-{number}")).collect();
    let pr = read(&[("/body", json!(keys.join(" ")))]).await;
    assert_eq!(pr.also.len(), 100);
}

/// GitHub doesn't say its name to a token that may not read teams.
#[tokio::test(start_paused = true)]
async fn a_team_without_a_name_is_shown_and_a_gap() {
    for kind in ["Team", "EnterpriseTeam"] {
        let world = World::without_teams(&[PAY], &[]).await;
        let mut pr = node(7);
        let team = json!({"requestedReviewer": {"__typename": kind}});
        pr["reviewRequests"] = json!({"totalCount": 1, "nodes": [team]});

        let pr = of_world(&world, pr).await;

        let names: Vec<_> = pr.reviewers.iter().map(Review::name).collect();
        assert_eq!(names, ["unnamed (team)"], "{kind}");
        let unread = Gap::SourceFailed("the name of a team".into());
        assert_eq!(gaps(&pr)[0], unread, "{kind}");
    }
}

/// GitHub may have others by now, and nobody is called a ghost for that.
#[tokio::test(start_paused = true)]
async fn a_reviewer_of_an_unknown_kind_is_a_gap() {
    let asked = json!({"totalCount": 1, "nodes": [
        {"requestedReviewer": {"__typename": "Oracle"}},
    ]});
    let pr = read(&[("/reviewRequests", asked)]).await;

    assert_eq!(pr.reviewers, []);
    let unread = Gap::SourceFailed("all reviewers".into());
    assert!(gaps(&pr).contains(&unread), "{:?}", gaps(&pr));
}

#[tokio::test(start_paused = true)]
async fn each_part_that_is_missing_is_a_gap() {
    let cut = json!({"totalCount": 12, "nodes": []});
    for (path, value, what) in [
        ("/reviewRequests", cut.clone(), "all reviewers"),
        ("/reviewRequests", Value::Null, "all reviewers"),
        ("/latestOpinionatedReviews", cut, "all reviews"),
        ("/latestOpinionatedReviews", Value::Null, "all reviews"),
    ] {
        let pr = read(&[(path, value)]).await;
        let failed = Gap::SourceFailed(what.into());
        assert_eq!(gaps(&pr)[0], failed, "{path}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_field_that_github_refuses_is_a_gap() {
    let world = World::new(&[PAY], &[]).await;
    let data = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequests": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [node(7), node(8)],
        },
    }});
    let path = "repository.pullRequests.nodes.1.reviewDecision";
    world.breaks(PAY, Reply::graph(&data, &[("FORBIDDEN", path)]));

    let prs = world.fetch(&whole()).await.data.expect("data").prs;

    let refused = Gap::SourceFailed("all of the pull request".into());
    assert!(!gaps(&prs[0]).contains(&refused));
    assert!(gaps(&prs[1]).contains(&refused));
}

/// A terminal would obey them.
#[tokio::test(start_paused = true)]
async fn codes_in_names_are_left_out() {
    let odd = "le\u{1b}[31mna\u{202e}";
    let asked = json!({"totalCount": 1, "nodes": [
        {"requestedReviewer": {"__typename": "User", "databaseId": 103, "login": odd}},
    ]});
    let author = json!({"__typename": "User", "databaseId": 102, "login": odd});
    let pr = read(&[("/author", author), ("/reviewRequests", asked)]).await;

    // Without its first character, a code is only text.
    assert_eq!(pr.author, person("102", "le[31mna"));
    assert_eq!(pr.reviewers[0].person, person("103", "le[31mna"));
}
