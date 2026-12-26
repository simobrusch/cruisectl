use jiff::SignedDuration;
use serde_json::{Value, json};

use super::*;
use crate::domain::RerunWhat;
use crate::github::client::Client;
use crate::github::fake::{API, Data, Fake, Reply, Seen};
use crate::github::tests::start;

const ALEX: &str = "101";
const RUN: &str = "/repos/shop/pay/actions/runs/9";
const JOB: &str = "/repos/shop/pay/actions/jobs/31";
const RUNS: &str = "/repos/shop/pay/actions/workflows/7/runs";
const START: &str = "/repos/shop/pay/actions/workflows/7/dispatches";

fn days_ago(days: i64) -> String {
    let at = Timestamp::now() - SignedDuration::from_hours(days * 24);
    at.to_string()
}

/// The run 9 as GitHub describes it, in its second attempt.
fn run(status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "id": 9,
        "run_attempt": 2,
        "status": status,
        "conclusion": conclusion,
        "head_branch": "main",
        "created_at": days_ago(1),
        "actor": {"id": 101},
        "triggering_actor": {"id": 102},
    })
}

/// The job 31, which belongs to this run and started in this attempt.
fn job(run: u64, attempt: impl Into<Value>) -> Value {
    json!({"id": 31, "run_id": run, "run_attempt": attempt.into(), "name": "lint"})
}

fn failed() -> Value {
    run("completed", Some("failure"))
}

fn with(mut run: Value, name: &str, value: impl Into<Value>) -> Value {
    run[name] = value.into();
    run
}

async fn github(run: Value) -> (Fake, Client) {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    start(data.page(RUN, run).page(JOB, job(9, 2))).await
}

fn rerun(what: RerunWhat) -> Deed {
    Deed::Rerun {
        repo: "shop/pay".into(),
        run: 9,
        attempt: 2,
        what,
    }
}

fn cancel(force: bool) -> Deed {
    Deed::Cancel {
        repo: "shop/pay".into(),
        run: 9,
        attempt: 2,
        force,
    }
}

fn begin() -> Deed {
    Deed::Start {
        repo: "shop/pay".into(),
        workflow: 7,
        branch: "main".into(),
        inputs: vec![
            ("size".into(), "small".into()),
            ("notify".into(), "true".into()),
        ],
    }
}

async fn send(client: &Client, deed: &Deed) -> Result<Made, Failed> {
    make(&Hands::new(client, ALEX), deed).await
}

/// All that was sent to change something.
fn changes(fake: &Fake) -> Vec<Seen> {
    let mut seen = fake.seen();
    seen.retain(|seen| seen.method != "GET");
    seen
}

fn paths(fake: &Fake) -> Vec<String> {
    let paths = changes(fake).into_iter();
    paths.map(|seen| seen.url.path().to_string()).collect()
}

/// Why nothing was sent for this run.
async fn objection(run: Value, deed: Deed) -> String {
    let (fake, client) = github(run).await;
    let made = send(&client, &deed).await;
    assert_eq!(paths(&fake), [""; 0]);
    match made {
        Err(Failed::NotSent(why)) => why,
        other => panic!("it was sent: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_starts_again_as_the_user_wants_it() {
    for (what, path) in [
        (RerunWhat::All, "/repos/shop/pay/actions/runs/9/rerun"),
        (
            RerunWhat::Failed,
            "/repos/shop/pay/actions/runs/9/rerun-failed-jobs",
        ),
        (RerunWhat::Job(31), "/repos/shop/pay/actions/jobs/31/rerun"),
    ] {
        let (fake, client) = github(failed()).await;
        fake.on("POST", API, path, Reply::json(201, &json!({})));

        assert_eq!(send(&client, &rerun(what)).await, Ok(Made::Done));

        assert_eq!(paths(&fake), [path]);
    }
}

#[tokio::test(start_paused = true)]
async fn what_can_not_start_again_is_said_before_anything_is_sent() {
    let again = || rerun(RerunWhat::All);
    for (run, expected) in [
        (
            with(failed(), "run_attempt", 3),
            "The run was started again meanwhile. Look at it again.",
        ),
        (
            run("in_progress", None),
            "The run isn't over yet. Wait for its end, or cancel it first.",
        ),
        (
            with(failed(), "created_at", days_ago(31)),
            "GitHub starts a run again only for 30 days, and this one is older. Start its \
             workflow anew with :run.",
        ),
    ] {
        assert_eq!(objection(run, again()).await, expected);
    }
    let last = with(failed(), "run_attempt", 51);
    let deed = Deed::Rerun {
        repo: "shop/pay".into(),
        run: 9,
        attempt: 51,
        what: RerunWhat::Failed,
    };
    assert_eq!(
        objection(last, deed).await,
        "GitHub starts a run again at most 50 times, and this one has had them all. Start its \
         workflow anew with :run."
    );
}

/// A job that wasn't started again keeps its old attempt, and GitHub refuses it then.
#[tokio::test(start_paused = true)]
async fn a_job_of_an_older_attempt_can_not_run_alone() {
    let old = "GitHub can't run this job alone, because the last attempt didn't include it. \
               Run all jobs again.";
    let newer = "The run was started again meanwhile. Look at it again.";
    let other = "This job isn't in this run. Look at the run again.";
    for (job, why) in [
        (job(9, 1), Some(old)),
        (job(9, 3), Some(newer)),
        (job(8, 2), Some(other)),
        // Nobody knows, so GitHub decides.
        (job(9, Value::Null), None),
    ] {
        let (fake, client) = github(failed()).await;
        fake.edit(|github| github.put(JOB, job));
        let path = "/repos/shop/pay/actions/jobs/31/rerun";
        fake.on("POST", API, path, Reply::json(201, &json!({})));

        let made = send(&client, &rerun(RerunWhat::Job(31))).await;

        let expected = why.map_or(Ok(Made::Done), |why| Err(Failed::NotSent(why.into())));
        assert_eq!(made, expected);
        assert_eq!(paths(&fake).len(), usize::from(why.is_none()));
    }
}

/// A header names what the address needs, whatever is wrong.
#[tokio::test(start_paused = true)]
async fn a_refusal_keeps_the_words_of_github() {
    let (fake, client) = github(failed()).await;
    let path = "/repos/shop/pay/actions/jobs/31/rerun";
    let why = "Only jobs from the current attempt can be re-run";
    let reply = Reply::says(403, why).header("x-accepted-github-permissions", "actions=write");
    fake.on("POST", API, path, reply);

    let made = send(&client, &rerun(RerunWhat::Job(31))).await;

    let said = made.expect_err("a refusal").to_string();
    let expected = format!("GitHub doesn't let your login do this: {why} (needs actions: write)");
    assert_eq!(said, expected);
}

#[tokio::test(start_paused = true)]
async fn a_run_of_which_nobody_knows_the_state_is_left_alone() {
    let (fake, client) = github(failed()).await;
    fake.on("GET", API, RUN, Reply::text(200, "<html>"));

    let made = send(&client, &rerun(RerunWhat::All)).await;

    assert!(matches!(made, Err(Failed::NotSent(_))), "{made:?}");
    assert_eq!(paths(&fake), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_run_is_cancelled_the_way_the_user_wants_it() {
    for (force, path) in [
        (false, "/repos/shop/pay/actions/runs/9/cancel"),
        (true, "/repos/shop/pay/actions/runs/9/force-cancel"),
    ] {
        for status in ["in_progress", "queued", "waiting"] {
            let (fake, client) = github(run(status, None)).await;
            fake.on("POST", API, path, Reply::json(202, &json!({})));

            assert_eq!(send(&client, &cancel(force)).await, Ok(Made::Done));

            assert_eq!(paths(&fake), [path]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_finished_run_cannot_be_cancelled() {
    for force in [false, true] {
        assert_eq!(
            objection(failed(), cancel(force)).await,
            "The run is over already, so there is nothing to cancel."
        );
        let again = with(run("in_progress", None), "run_attempt", 3);
        assert_eq!(
            objection(again, cancel(force)).await,
            "The run was started again meanwhile. Look at it again."
        );
    }
    // It ended while the wish was on its way.
    let (fake, client) = github(run("in_progress", None)).await;
    let path = "/repos/shop/pay/actions/runs/9/cancel";
    let why = "Cannot cancel a workflow run that is completed.";
    fake.on("POST", API, path, Reply::says(409, why));
    let made = send(&client, &cancel(false)).await;
    assert_eq!(made, Err(Failed::Conflict(why.into())));
}

#[tokio::test(start_paused = true)]
async fn a_start_names_the_branch_and_all_values() {
    let (fake, client) = github(failed()).await;
    let answer = json!({"workflow_run_id": 77, "html_url": "https://github.com/x"});
    fake.on("POST", API, START, Reply::json(200, &answer));

    assert_eq!(send(&client, &begin()).await, Ok(Made::Started(Some(77))));

    let sent = changes(&fake);
    assert_eq!(sent.len(), 1);
    let inputs = json!({"size": "small", "notify": "true"});
    assert_eq!(sent[0].json(), json!({"ref": "main", "inputs": inputs}));
}

#[tokio::test(start_paused = true)]
async fn a_start_without_a_number_is_still_a_start() {
    let (fake, client) = github(failed()).await;
    fake.on("POST", API, START, Reply::text(204, ""));

    assert_eq!(send(&client, &begin()).await, Ok(Made::Started(None)));
}

#[tokio::test(start_paused = true)]
async fn a_start_from_something_else_than_a_branch_is_not_sent() {
    let (fake, client) = github(failed()).await;
    let deed = Deed::Start {
        repo: "shop/pay".into(),
        workflow: 7,
        branch: "main~1".into(),
        inputs: Vec::new(),
    };

    let made = send(&client, &deed).await;

    assert!(matches!(made, Err(Failed::NotSent(_))), "{made:?}");
    assert_eq!(paths(&fake), [""; 0]);
}

/// The time of the start, as GitHub tells it.
fn since() -> Timestamp {
    "2026-12-24T10:00:05.7Z".parse().expect("a time")
}

async fn found(client: &Client, deed: &Deed) -> Result<Found, Failed> {
    let sent = Sent {
        since: Some(since()),
        ..Sent::default()
    };
    find(&Reader::new(client.for_user()), deed, &sent).await
}

/// What became of the deed if the run looks like this now.
async fn became(run: Value, deed: Deed) -> Found {
    let (fake, client) = github(run).await;
    let found = found(&client, &deed).await.expect("an answer");
    assert_eq!(paths(&fake), [""; 0]);
    found
}

#[tokio::test(start_paused = true)]
async fn a_rerun_that_happened_is_not_repeated() {
    let made = Found::Made(Made::Done);
    for what in [RerunWhat::All, RerunWhat::Failed, RerunWhat::Job(31)] {
        let again = with(run("queued", None), "run_attempt", 3);
        assert_eq!(became(again, rerun(what)).await, made);
        assert_eq!(became(failed(), rerun(what)).await, Found::NotMade(None));
        // It was over when the wish was sent, so something happens to it.
        let moves = run("queued", None);
        assert_eq!(became(moves, rerun(what)).await, Found::Unclear);
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_cancelled_run_proves_a_cancel() {
    let why = "The run ended before it could be cancelled.";
    let again = with(run("in_progress", None), "run_attempt", 3);
    for (run, expected) in [
        (run("completed", Some("cancelled")), Found::Made(Made::Done)),
        (failed(), Found::NotMade(Some(why.into()))),
        // Its jobs may still clean up.
        (run("in_progress", None), Found::Unclear),
        (again, Found::Unclear),
    ] {
        for force in [false, true] {
            assert_eq!(became(run.clone(), cancel(force)).await, expected);
        }
    }
}

/// A run of the workflow that somebody has started by hand.
fn started(id: u64, by: u64, at: &str) -> Value {
    let run = with(run("queued", None), "id", id);
    let run = with(run, "actor", json!({"id": by}));
    with(run, "created_at", at)
}

async fn started_among(runs: &[Value]) -> (Seen, Found) {
    let (fake, client) = github(failed()).await;
    let page = json!({"total_count": runs.len(), "workflow_runs": runs});
    fake.edit(|github| github.put(RUNS, page));
    let found = found(&client, &begin()).await.expect("an answer");
    assert_eq!(paths(&fake), [""; 0]);
    let seen = fake.seen();
    (seen.last().expect("a question").clone(), found)
}

#[tokio::test(start_paused = true)]
async fn a_start_without_an_answer_never_starts_twice() {
    let mine = |id| started(id, 101, "2026-12-24T10:00:05Z");
    let others = [
        started(1, 102, "2026-12-24T10:00:07Z"),
        started(2, 101, "2026-12-24T10:00:04Z"),
        with(mine(3), "head_branch", "topic"),
        with(mine(4), "head_branch", Value::Null),
        with(mine(5), "actor", Value::Null),
    ];

    let (seen, one) = started_among(&[&others[..], &[mine(6)]].concat()).await;
    assert_eq!(one, Found::Made(Made::Started(Some(6))));
    let asked: Vec<(String, String)> = seen.url.query_pairs().into_owned().collect();
    for (name, value) in [
        ("event", "workflow_dispatch"),
        ("created", ">=2026-12-24T10:00:05Z"),
    ] {
        assert!(asked.contains(&(name.into(), value.into())), "{asked:?}");
    }

    // GitHub can be slow to show it, so nobody may believe that it isn't there.
    assert_eq!(started_among(&others).await.1, Found::Unclear);
    assert_eq!(started_among(&[mine(6), mine(7)]).await.1, Found::Unclear);
}

/// Another one could be mine too.
#[tokio::test(start_paused = true)]
async fn a_run_in_a_list_that_lacks_some_is_not_surely_the_one() {
    let run = started(6, 101, "2026-12-24T10:00:05Z");
    let page = Reply::json(200, &json!({"total_count": 1, "workflow_runs": [run]}));
    for (reply, expected) in [
        (page.clone(), Found::Made(Made::Started(Some(6)))),
        (
            page.header("X-GitHub-SSO", "partial-results; organizations=1"),
            Found::Unclear,
        ),
    ] {
        let (fake, client) = github(failed()).await;
        fake.on("GET", API, RUNS, reply);
        assert_eq!(found(&client, &begin()).await, Ok(expected));
    }
}

#[tokio::test(start_paused = true)]
async fn a_start_from_a_whole_name_is_found_by_its_branch() {
    let (fake, client) = github(failed()).await;
    let run = started(6, 101, "2026-12-24T10:00:05Z");
    let page = json!({"total_count": 1, "workflow_runs": [run]});
    fake.edit(|github| github.put(RUNS, page));
    let deed = Deed::Start {
        repo: "shop/pay".into(),
        workflow: 7,
        branch: "refs/heads/main".into(),
        inputs: Vec::new(),
    };

    let made = found(&client, &deed).await;

    assert_eq!(made, Ok(Found::Made(Made::Started(Some(6)))));
}

#[tokio::test(start_paused = true)]
async fn without_a_time_nobody_looks_for_a_start() {
    let (fake, client) = github(failed()).await;
    let before = fake.seen().len();

    let found = find(&Reader::new(client), &begin(), &Sent::default()).await;

    assert_eq!(found, Ok(Found::Unclear));
    assert_eq!(fake.seen().len(), before);
}
