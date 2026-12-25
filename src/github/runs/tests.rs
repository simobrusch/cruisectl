//! The runs of a made-up repo.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::domain::fixtures::snapshot;
use crate::domain::{RunIndex, RunState, Sha, Snapshot};
use crate::github::client::Client;
use crate::github::fake::{API, Data, Fake, Reply, Seen};
use crate::github::tests::start;

const PAY: &str = "/repos/shop/pay";
const RUNS: &str = "/repos/shop/pay/actions/runs";
const WORKFLOWS: &str = "/repos/shop/pay/actions/workflows";

/// A run of the repo itself on `main`, as GitHub describes it.
pub(in crate::github) fn run(id: u64, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "id": id,
        "name": "CI",
        "path": ".github/workflows/ci.yml",
        "workflow_id": 7,
        "head_branch": "main",
        "head_sha": format!("c0{id}"),
        "run_attempt": 1,
        "event": "push",
        "status": status,
        "conclusion": conclusion,
        "html_url": format!("https://github.com/shop/pay/actions/runs/{id}"),
        "created_at": "2026-12-24T10:00:00Z",
        "run_started_at": "2026-12-24T10:00:00Z",
        "updated_at": "2026-12-24T10:05:00Z",
        "repository": {"id": 1, "full_name": "shop/pay"},
        "head_repository": {"id": 1, "full_name": "shop/pay"},
    })
}

pub(in crate::github) fn passed(id: u64) -> Value {
    run(id, "completed", Some("success"))
}

pub(in crate::github) fn failed(id: u64) -> Value {
    run(id, "completed", Some("failure"))
}

pub(in crate::github) fn running(id: u64) -> Value {
    run(id, "in_progress", None)
}

pub(in crate::github) fn waiting(id: u64) -> Value {
    run(id, "waiting", None)
}

/// The run with these fields instead of its own.
pub(in crate::github) fn with(mut run: Value, fields: Value) -> Value {
    let Value::Object(fields) = fields else {
        panic!("no fields")
    };
    for (name, value) in fields {
        run[name] = value;
    }
    run
}

pub(in crate::github) fn job(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "id": id,
        "name": name,
        "run_attempt": 1,
        "status": status,
        "conclusion": conclusion,
        "started_at": "2026-12-24T10:00:10Z",
        "completed_at": conclusion.map(|_| "2026-12-24T10:02:20Z"),
        "steps": [{"number": 1, "name": "Check out", "status": status, "conclusion": conclusion}],
    })
}

struct Repo {
    fake: Fake,
    client: Client,
    runs: Runs,
}

impl Repo {
    async fn with(runs: impl IntoIterator<Item = Value>) -> Self {
        let mut data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
        let ci = json!({"id": 7, "name": "CI", "path": ".github/workflows/ci.yml"});
        data.actions.put_workflow(PAY, ci);
        for run in runs {
            data.actions.put(PAY, run);
        }
        let (fake, client) = start(data).await;
        let runs = Runs::default();
        Self { fake, client, runs }
    }

    fn put(&self, run: Value) {
        self.fake.edit(|github| github.actions.put(PAY, run));
    }

    fn put_jobs(&self, run: u64, jobs: Vec<Value>) {
        self.fake.edit(|github| github.actions.put_jobs(run, jobs));
    }

    async fn try_read(&self, round: RunRound<'_>) -> Result<ReadRuns, Failed> {
        let round = RunRound {
            repo: "shop/pay",
            ..round
        };
        let reader = Reader::new(self.client.clone());
        self.runs.read(&reader, &round).await
    }

    async fn read(&self, round: RunRound<'_>) -> ReadRuns {
        self.try_read(round).await.expect("runs")
    }

    /// What was asked for until now, without the address of the repo. The list of
    /// workflows is left out.
    fn asked(&self) -> Vec<String> {
        let mut seen = self.seen();
        seen.retain(|seen| seen.url.path() != WORKFLOWS);
        let seen = seen.into_iter();
        let path = |seen: Seen| seen.url.path().replace(RUNS, "runs");
        seen.map(path).collect()
    }

    /// Whose jobs a round with everything due asks for, and what it finds.
    async fn jobs_asked(&self) -> (Vec<String>, ReadRuns) {
        let before = self.asked().len();
        let read = self.read(due()).await;
        let mut asked = self.asked().split_off(before);
        asked.retain(|path| path.ends_with("jobs"));
        asked.dedup();
        (asked, read)
    }

    /// GitHub has a problem with this path from now on.
    fn break_down(&self, path: &str) {
        self.fake.on("GET", API, path, Reply::text(502, ""));
    }

    fn seen(&self) -> Vec<Seen> {
        let seen = self.fake.seen().into_iter();
        seen.filter(|seen| seen.url.path() != "/user").collect()
    }
}

fn due() -> RunRound<'static> {
    let due = RunsDue {
        jobs: JobsDue::All,
        waiting: true,
        workflows: false,
    };
    RunRound {
        due,
        ..RunRound::default()
    }
}

fn ids(read: &ReadRuns) -> Vec<u64> {
    read.runs.iter().map(|run| run.id).collect()
}

fn find(read: &ReadRuns, id: u64) -> &Run {
    let run = read.runs.iter().find(|run| run.id == id);
    run.expect("the run")
}

/// The IDs of the runs that newer ones have replaced.
fn superseded(runs: Vec<Run>) -> Vec<u64> {
    let s = Snapshot { runs, ..snapshot() };
    let index = RunIndex::new(&s);
    let replaced = s.runs.iter().filter(|run| index.is_superseded(run));
    replaced.map(|run| run.id).collect()
}

fn names(run: &Run) -> Option<Vec<&str>> {
    let jobs = run.jobs.as_ref()?.iter();
    Some(jobs.map(|job| job.name.as_str()).collect())
}

#[tokio::test(start_paused = true)]
async fn a_run_says_what_github_says() {
    let started = json!({
        "run_attempt": 3,
        "run_started_at": "2026-12-24T11:30:00Z",
        "head_branch": "feat/card",
        "event": "pull_request",
    });
    let repo = Repo::with([with(failed(4), started)]).await;

    let read = repo.read(RunRound::default()).await;

    let expected = Run {
        id: 4,
        attempt: 3,
        repo: "shop/pay".into(),
        workflow: "CI".into(),
        series: "7".into(),
        branch: "feat/card".into(),
        head: Sha("c04".into()),
        event: "pull_request".into(),
        url: "https://github.com/shop/pay/actions/runs/4".into(),
        pr: None,
        state: RunState::Failed,
        jobs: None,
        // The time of this attempt, not of the first one.
        at: "2026-12-24T11:30:00Z".parse().expect("a time"),
    };
    assert_eq!(read.runs, [expected]);
    assert!(!read.is_cut && read.gone.is_empty() && read.trouble.is_none());
}

#[tokio::test(start_paused = true)]
async fn every_state_has_its_meaning() {
    use RunState::*;
    let states = [
        ("queued", None, Queued),
        ("requested", None, Queued),
        ("pending", None, Queued),
        ("in_progress", None, Running),
        ("waiting", None, WaitingForApproval),
        ("completed", Some("success"), Passed),
        ("completed", Some("failure"), Failed),
        ("completed", Some("cancelled"), Cancelled),
        ("completed", Some("skipped"), Skipped),
        ("completed", Some("timed_out"), TimedOut),
        ("completed", Some("action_required"), ActionRequired),
        ("completed", Some("startup_failure"), StartupFailure),
        ("completed", Some("neutral"), Neutral),
        ("completed", Some("stale"), Stale),
        // Never taken for something that passed or is still coming.
        ("completed", Some("something_new"), Other),
        ("completed", None, Other),
        ("something_new", None, Other),
    ];
    let runs = (1..).zip(states);
    let runs = runs.map(|(id, (status, conclusion, _))| run(id, status, conclusion));
    let repo = Repo::with(runs).await;

    let read = repo.read(RunRound::default()).await;

    for (id, (status, conclusion, state)) in (1..).zip(states) {
        assert_eq!(find(&read, id).state, state, "{status} {conclusion:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_newest_runs_are_read() {
    let repo = Repo::with((1..=25).map(passed)).await;

    let read = repo.read(RunRound::default()).await;

    assert_eq!(ids(&read), (6..=25).rev().collect::<Vec<_>>());
    assert!(read.is_cut);
    assert_eq!(repo.asked(), ["runs"]);
}

#[tokio::test(start_paused = true)]
async fn an_old_waiting_run_is_found() {
    let runs = (2..=25).map(passed).chain([waiting(1)]);
    let repo = Repo::with(runs).await;

    let read = repo.read(due()).await;

    assert_eq!(read.runs.len(), 21);
    assert_eq!(find(&read, 1).state, RunState::WaitingForApproval);
    let not_due = repo.read(RunRound::default()).await;
    assert!(!ids(&not_due).contains(&1) && not_due.is_cut);
}

#[tokio::test(start_paused = true)]
async fn a_whole_list_has_all_that_wait() {
    let repo = Repo::with([waiting(1), passed(2)]).await;

    let read = repo.read(due()).await;

    assert_eq!(ids(&read), [2, 1]);
    assert!(!read.is_cut);
    let lists = repo.asked().into_iter().filter(|path| path == "runs");
    assert_eq!(lists.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_rerun_replaces_its_old_attempt() {
    let again = json!({"run_attempt": 2, "run_started_at": "2026-12-24T12:00:00Z"});
    let repo = Repo::with([failed(4)]).await;
    repo.put_jobs(4, vec![job(40, "build", "completed", Some("failure"))]);
    let before = repo.read(RunRound::default()).await;
    assert_eq!((before.runs[0].attempt, before.runs.len()), (1, 1));

    repo.put(with(running(4), again.clone()));
    let after = repo.read(RunRound::default()).await;
    assert_eq!(after.runs.len(), 1);
    assert_eq!(after.runs[0].attempt, 2);
    assert_eq!(after.runs[0].state, RunState::Running);

    // It was started again between the two lists, in either order.
    let old = json!({"workflow_runs": [failed(4)]});
    let new = json!({"workflow_runs": [with(waiting(4), again)]});
    for lists in [[&old, &new], [&new, &old]] {
        let repo = Repo::with([]).await;
        let next = format!("<http://{API}{RUNS}?page=2>; rel=\"next\"");
        for list in lists {
            let reply = Reply::json(200, list).header("Link", &next);
            repo.fake.on("GET", API, RUNS, reply);
        }
        let read = repo.read(due()).await;
        let runs: Vec<_> = read.runs.iter().map(|x| (x.id, x.attempt)).collect();
        assert_eq!(runs, [(4, 2)]);
    }
}

#[tokio::test(start_paused = true)]
async fn of_two_copies_the_later_one_counts() {
    let early = with(running(4), json!({"updated_at": "2026-12-24T10:01:00Z"}));
    // The second pair changed within a second, so only the order tells.
    for copies in [[passed(4), early], [running(4), passed(4)]] {
        let repo = Repo::with([]).await;
        let next = format!("<http://{API}{RUNS}?page=2>; rel=\"next\"");
        for run in copies {
            let list = json!({"workflow_runs": [run]});
            let reply = Reply::json(200, &list).header("Link", &next);
            repo.fake.on("GET", API, RUNS, reply);
        }

        let read = repo.read(due()).await;

        assert_eq!(read.runs.len(), 1);
        assert_eq!(read.runs[0].state, RunState::Passed);
    }
}

#[tokio::test(start_paused = true)]
async fn a_foreign_fork_is_not_our_pr() {
    let of = |fork: Value| json!({"event": "pull_request", "head_repository": fork});
    let fork = json!({"id": 2, "full_name": "octocat/pay"});
    // Even if GitHub says that it belongs to one of ours.
    let ours = json!({"pull_requests": [{"number": 9}]});
    let repo = Repo::with([
        failed(1),
        with(with(failed(2), of(fork)), ours),
        with(failed(3), of(Value::Null)),
    ])
    .await;

    let read = repo.read(RunRound::default()).await;

    assert_eq!(find(&read, 1).branch, "main");
    assert_eq!(find(&read, 2).branch, "octocat:main");
    assert_eq!(find(&read, 3).branch, "unknown:main");
    assert!(read.runs.iter().all(|run| run.pr.is_none()));
    assert!(read.runs.iter().all(|run| run.repo == "shop/pay"));
}

#[tokio::test(start_paused = true)]
async fn a_run_without_jobs_shows() {
    let broken = json!({
        "name": ".github/workflows/deploy.yml",
        "path": ".github/workflows/deploy.yml",
        "workflow_id": 9,
        "head_branch": null,
    });
    let broken = with(run(1, "completed", Some("startup_failure")), broken);
    let repo = Repo::with([broken]).await;

    let on_screen = Some(1);
    let read = repo.read(RunRound { on_screen, ..due() }).await;

    let run = find(&read, 1);
    assert_eq!(run.state, RunState::StartupFailure);
    assert_eq!(run.jobs, Some(Vec::new()));
    assert_eq!(run.workflow, "deploy.yml");
    assert_eq!(run.branch, "no branch");
}

#[tokio::test(start_paused = true)]
async fn workflows_with_the_same_name_are_told_apart() {
    let repo = Repo::with([failed(1)]).await;
    let read = repo.read(RunRound::default()).await;
    assert_eq!(find(&read, 1).workflow, "CI");

    // The older one keeps its name.
    let other = json!({"workflow_id": 8, "path": ".github/workflows/nightly.yml@main"});
    repo.put(with(passed(2), other));
    for _ in 0..2 {
        let read = repo.read(RunRound::default()).await;
        assert_eq!(find(&read, 1).workflow, "CI");
        assert_eq!(find(&read, 2).workflow, "CI (nightly.yml)");
    }
    let after_a_restart = Repo {
        runs: Runs::default(),
        ..repo
    };
    let read = after_a_restart.read(RunRound::default()).await;
    assert_eq!(find(&read, 1).workflow, "CI");
}

#[tokio::test(start_paused = true)]
async fn the_list_of_workflows_is_only_read_for_a_reason() {
    let repo = Repo::with([failed(1)]).await;
    let lists = || {
        let seen = repo.seen().into_iter();
        seen.filter(|seen| seen.url.path() == WORKFLOWS).count()
    };
    for expected in [1, 1] {
        repo.read(due()).await;
        assert_eq!(lists(), expected);
    }

    let release = json!({"id": 7, "name": "Release", "path": ".github/workflows/ci.yml"});
    repo.fake
        .edit(|github| github.actions.put_workflow(PAY, release));
    let due = RunsDue {
        workflows: true,
        ..RunsDue::default()
    };
    let round = || RunRound {
        due,
        ..RunRound::default()
    };
    let read = repo.read(round()).await;
    assert_eq!((find(&read, 1).workflow.as_str(), lists()), ("Release", 2));

    // What is known is enough.
    repo.break_down(WORKFLOWS);
    let read = repo.read(round()).await;
    assert_eq!(find(&read, 1).workflow, "Release");
    assert!(matches!(read.trouble, Some(Failed::NoAnswer(_))));
}

/// The one that passed is no longer read, so it keeps the name from before.
#[tokio::test(start_paused = true)]
async fn a_replaced_failure_stays_replaced_when_the_workflow_gets_another_name() {
    let repo = Repo::with([failed(1), passed(2)]).await;
    let before = repo.read(RunRound::default()).await.runs;
    assert_eq!(superseded(before.clone()), [1]);

    for id in 3..=30 {
        repo.put(with(passed(id), json!({"head_branch": "feat"})));
    }
    let build = json!({"id": 7, "name": "Build", "path": ".github/workflows/ci.yml"});
    repo.fake
        .edit(|github| github.actions.put_workflow(PAY, build));
    let due = RunsDue {
        workflows: true,
        ..RunsDue::default()
    };
    let round = RunRound {
        named: vec![1],
        due,
        ..RunRound::default()
    };
    let read = repo.read(round).await;

    let both = vec![find(&read, 1).clone(), before[0].clone()];
    assert_eq!([&both[0].workflow, &both[1].workflow], ["Build", "CI"]);
    assert_eq!(superseded(both), [1]);
}

/// Such as with `run-name`.
#[tokio::test(start_paused = true)]
async fn runs_with_names_of_their_own_are_of_one_workflow() {
    let named = |run, name: &str| with(run, json!({"name": name}));
    let runs = [
        named(failed(1), "Deploy 1.4"),
        named(passed(2), "Deploy 1.5"),
    ];
    let repo = Repo::with(runs).await;
    let deploy = json!({"id": 7, "name": "Deploy", "path": ".github/workflows/deploy.yml"});
    repo.fake
        .edit(|github| github.actions.put_workflow(PAY, deploy));

    let read = repo.read(RunRound::default()).await;

    assert!(read.runs.iter().all(|run| run.workflow == "Deploy"));
    assert_eq!(superseded(read.runs), [1]);
}

/// All of them are runs of the same workflow, and each has another name.
#[tokio::test(start_paused = true)]
async fn a_pass_of_dependabot_replaces_a_failure_only_for_the_same_language() {
    let of = |run, what: &str, number: u64| {
        let fields = json!({
            "workflow_id": 9,
            "name": format!("{what} in /. - Update #{number}"),
            "path": "dynamic/dependabot/dependabot-updates",
            "event": "dynamic",
        });
        with(run, fields)
    };
    let repo = Repo::with([
        of(failed(1), "cargo", 1_821_185_506),
        of(failed(2), "nix", 1_821_185_526),
        of(passed(3), "cargo", 1_821_185_601),
    ])
    .await;

    let read = repo.read(RunRound::default()).await;

    assert_eq!(find(&read, 1).workflow, "Dependabot: cargo in /.");
    assert_eq!(superseded(read.runs), [1]);
}

#[tokio::test(start_paused = true)]
async fn a_workflow_that_is_gone_goes_by_its_file() {
    let repo = Repo::with([passed(1)]).await;
    repo.fake
        .edit(|github| github.actions.delete_workflow(PAY, &json!(7)));

    // The second time, there is nothing new to learn about it.
    for _ in 0..2 {
        let read = repo.read(RunRound::default()).await;
        assert_eq!(find(&read, 1).workflow, "ci.yml");
        assert_eq!(read.trouble, None);
        repo.break_down(WORKFLOWS);
    }
    let seen = repo.seen().into_iter();
    let lists = seen.filter(|seen| seen.url.path() == WORKFLOWS);
    assert_eq!(lists.count(), 1);
}

/// Under another name than usual, nobody would know it.
#[tokio::test(start_paused = true)]
async fn a_run_of_an_unknown_workflow_is_not_shown_under_a_wrong_name() {
    let repo = Repo::with([passed(25)]).await;
    repo.break_down(WORKFLOWS);
    let read = repo.try_read(RunRound::default()).await;
    assert!(matches!(read, Err(Failed::NoAnswer(_))), "{read:?}");

    let repo = Repo::with((3..=25).map(passed)).await;
    let read = repo.read(RunRound::default()).await;
    assert_eq!(read.trouble, None);
    repo.put(with(passed(2), json!({"workflow_id": 8})));
    repo.break_down(WORKFLOWS);
    let named = vec![2];
    let read = repo
        .read(RunRound {
            named,
            ..RunRound::default()
        })
        .await;
    assert!(matches!(read.trouble, Some(Failed::NoAnswer(_))));
    assert_eq!(read.runs.len(), 20);
    assert!(!ids(&read).contains(&2) && read.gone.is_empty());
}

#[tokio::test(start_paused = true)]
async fn unchanged_runs_cost_nothing() {
    let runs = (3..=25).map(passed).chain([waiting(1), running(26)]);
    let repo = Repo::with(runs).await;
    let round = || RunRound {
        named: vec![3],
        on_screen: Some(25),
        ..due()
    };
    let first = repo.read(round()).await;
    let count = repo.seen().len();

    let second = repo.read(round()).await;

    let seen = repo.seen().split_off(count);
    let is_conditional = |seen: &Seen| seen.headers.contains_key("if-none-match");
    assert!(!seen.is_empty() && seen.iter().all(is_conditional));
    assert_eq!(first, second);
}

#[tokio::test(start_paused = true)]
async fn the_jobs_of_what_goes_on_are_read_when_it_is_time() {
    let repo = Repo::with([running(1), run(2, "queued", None), passed(3), failed(4)]).await;
    repo.put_jobs(
        1,
        vec![
            job(10, "build", "completed", Some("success")),
            job(11, "unit tests", "in_progress", None),
            job(12, "docs", "completed", Some("skipped")),
        ],
    );

    let read = repo.read(RunRound::default()).await;
    assert!(read.runs.iter().all(|run| run.jobs.is_none()));

    let read = repo.read(due()).await;
    let jobs = find(&read, 1).known_jobs();
    let states: Vec<_> = jobs
        .iter()
        .map(|x| (&*x.name, x.state, x.seconds))
        .collect();
    assert_eq!(
        states,
        [
            ("build", RunState::Passed, Some(130)),
            ("unit tests", RunState::Running, None),
            ("docs", RunState::Skipped, None),
        ]
    );
    // Nobody has asked for these.
    assert!(jobs.iter().all(|job| job.steps.is_empty()));
    assert_eq!(find(&read, 2).jobs, Some(Vec::new()));
    assert_eq!([3, 4].map(|id| names(find(&read, id))), [None, None]);
}

#[tokio::test(start_paused = true)]
async fn the_run_on_the_screen_has_its_jobs_and_steps() {
    let repo = Repo::with([failed(1), failed(2)]).await;
    repo.put_jobs(1, vec![job(10, "build", "completed", Some("failure"))]);
    let on_screen = Some(1);

    let read = repo
        .read(RunRound {
            on_screen,
            ..RunRound::default()
        })
        .await;

    let steps = &find(&read, 1).known_jobs()[0].steps;
    assert_eq!((steps[0].number, &*steps[0].name), (1, "Check out"));
    assert_eq!(steps[0].state, RunState::Failed);
    assert_eq!(find(&read, 2).jobs, None);
}

#[tokio::test(start_paused = true)]
async fn the_jobs_are_read_once_more_when_a_run_ends() {
    let repo = Repo::with([running(1)]).await;
    repo.put_jobs(1, vec![job(10, "build", "in_progress", None)]);
    repo.read(due()).await;

    repo.put(failed(1));
    repo.put_jobs(1, vec![job(10, "build", "completed", Some("failure"))]);
    let read = repo.read(RunRound::default()).await;
    assert_eq!(find(&read, 1).known_jobs()[0].state, RunState::Failed);

    let count = repo.asked().len();
    repo.read(due()).await;
    assert_eq!(repo.asked()[count..], ["runs"]);
}

#[tokio::test(start_paused = true)]
async fn whoever_has_no_answer_gets_the_jobs_of_an_ended_run_again() {
    let repo = Repo::with([running(1)]).await;
    repo.read(due()).await;
    repo.put(failed(1));

    for (whole, expected) in [(false, true), (false, false), (true, true)] {
        let read = repo.read(RunRound { whole, ..due() }).await;
        assert_eq!(find(&read, 1).jobs.is_some(), expected);
    }
}

/// A round in which it's time for nothing else.
fn only_reruns() -> RunRound<'static> {
    let due = RunsDue {
        jobs: JobsDue::Reruns,
        ..RunsDue::default()
    };
    RunRound {
        due,
        ..RunRound::default()
    }
}

/// The second attempt of this run.
fn again(run: Value) -> Value {
    with(run, json!({"run_attempt": 2}))
}

/// The one job of a run, as GitHub lists it for this attempt.
fn lint_of(attempt: u32) -> Vec<Value> {
    let job = job(10, "lint", "completed", Some("failure"));
    vec![with(job, json!({"run_attempt": attempt}))]
}

/// GitHub copies the jobs that weren't started again with their old start. Only this
/// list tells that they are of the new attempt.
#[tokio::test(start_paused = true)]
async fn the_jobs_of_a_rerun_are_read_as_soon_as_it_is_seen() {
    for run in [passed(1), failed(1), running(1)] {
        let repo = Repo::with([again(run), passed(2)]).await;
        repo.put_jobs(1, lint_of(2));

        // Little is left of what GitHub allows.
        let read = repo.read(RunRound::default()).await;
        assert_eq!(names(find(&read, 1)), None);

        let read = repo.read(only_reruns()).await;
        assert_eq!(names(find(&read, 1)), Some(vec!["lint"]));
        assert_eq!(names(find(&read, 2)), None);

        let count = repo.asked().len();
        repo.read(only_reruns()).await;
        assert_eq!(repo.asked()[count..], ["runs"]);

        // Whoever has lost an answer needs them again.
        let whole = RunRound {
            whole: true,
            ..only_reruns()
        };
        assert!(find(&repo.read(whole).await, 1).jobs.is_some());
    }
}

/// The engine only keeps the jobs of a run that is still in the same state.
#[tokio::test(start_paused = true)]
async fn the_jobs_of_a_rerun_are_read_again_when_its_state_changes() {
    let repo = Repo::with([]).await;
    repo.put_jobs(1, lint_of(2));
    for state in [run(1, "queued", None), running(1), waiting(1), failed(1)] {
        repo.put(again(state));
        for is_new in [true, false] {
            let read = repo.read(only_reruns()).await;
            let run = find(&read, 1);
            assert_eq!(run.jobs.is_some(), is_new, "{:?}", run.state);
        }
    }
}

/// Each of them would cost a request in every round, for as long as it is in the list.
#[tokio::test(start_paused = true)]
async fn a_rerun_whose_jobs_can_not_be_had_is_seldom_asked_for() {
    let repo = Repo::with([again(passed(1))]).await;
    repo.put_jobs(1, lint_of(1));
    let mut asked = Vec::new();
    for round in 1..=21 {
        let (jobs, read) = repo.jobs_asked().await;
        assert_eq!(find(&read, 1).jobs, None);
        if !jobs.is_empty() {
            asked.push(round);
        }
    }
    assert_eq!(asked, [1, 11, 21]);

    repo.put_jobs(1, lint_of(2));
    for _ in 22..=31 {
        repo.jobs_asked().await;
    }
    let count = repo.asked().len();
    for _ in 32..=50 {
        repo.jobs_asked().await;
    }
    assert!(repo.asked()[count..].iter().all(|path| path == "runs"));
}

/// First for the test system, then for the real one.
#[tokio::test(start_paused = true)]
async fn a_run_that_waits_again_shows_what_it_waits_for_now() {
    let deploy = |staging: Value, production: &str| {
        let production = job(11, "production", production, None);
        vec![
            with(job(10, "staging", "waiting", None), staging),
            production,
        ]
    };
    let done = json!({"status": "completed", "conclusion": "success"});
    for sees_it_run in [false, true] {
        let repo = Repo::with([waiting(1)]).await;
        repo.put_jobs(1, deploy(json!({}), "queued"));
        repo.read(due()).await;
        if sees_it_run {
            repo.put(running(1));
            repo.read(RunRound::default()).await;
        }

        repo.put(waiting(1));
        repo.put_jobs(1, deploy(done.clone(), "waiting"));
        let read = repo.read(due()).await;

        let states: Vec<_> = find(&read, 1)
            .known_jobs()
            .iter()
            .map(|x| x.state)
            .collect();
        assert_eq!(states, [RunState::Passed, RunState::WaitingForApproval]);
    }
}

#[tokio::test(start_paused = true)]
async fn the_run_on_the_screen_goes_first() {
    let repo = Repo::with((1..=18).map(running)).await;
    for id in [18, 18, 1] {
        let on_screen = Some(id);
        let read = repo.read(RunRound { on_screen, ..due() }).await;
        assert!(find(&read, id).jobs.is_some());
    }
}

/// Otherwise nobody would ever read them.
#[tokio::test(start_paused = true)]
async fn jobs_that_could_not_be_read_are_asked_for_again() {
    let of_attempt = |attempt: u32| {
        let job = job(10, "build", "completed", Some("failure"));
        let jobs = json!({"jobs": [with(job, json!({"run_attempt": attempt}))]});
        Reply::json(200, &jobs)
    };
    for hiccup in [
        Reply::json(200, &json!({"message": "Something else"})),
        // The jobs lag behind.
        of_attempt(3),
    ] {
        let repo = Repo::with([running(1)]).await;
        repo.read(due()).await;
        repo.put(failed(1));
        for reply in [hiccup, of_attempt(1)] {
            repo.fake.on("GET", API, &format!("{RUNS}/1/jobs"), reply);
        }

        let read = repo.read(due()).await;
        assert_eq!(find(&read, 1).jobs, None);
        let read = repo.read(due()).await;
        assert!(find(&read, 1).jobs.is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn many_running_runs_take_turns() {
    let repo = Repo::with((1..=18).map(running)).await;

    let mut asked = Vec::new();
    for _ in 0..2 {
        let (jobs, _) = repo.jobs_asked().await;
        assert_eq!(jobs.len(), MOST_READ);
        asked.extend(jobs);
    }

    asked.sort();
    asked.dedup();
    assert_eq!(asked.len(), 18);
}

#[tokio::test(start_paused = true)]
async fn jobs_of_another_attempt_are_not_shown() {
    let of = |attempt: u32| {
        let job = job(10, "build", "completed", Some("failure"));
        with(job, json!({"run_attempt": attempt}))
    };
    let second = with(running(1), json!({"run_attempt": 2}));
    let repo = Repo::with([second]).await;

    // Started again after the list was read, or the jobs lag behind.
    for attempts in [vec![2, 3], vec![1, 1]] {
        repo.put_jobs(1, attempts.into_iter().map(of).collect());
        assert_eq!(find(&repo.read(due()).await, 1).jobs, None);
    }
    // Only what failed was started again.
    repo.put_jobs(1, vec![of(1), of(2)]);
    assert_eq!(find(&repo.read(due()).await, 1).known_jobs().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn all_jobs_of_a_large_run_are_read_or_none() {
    let jobs = |count: u64| {
        let jobs = (1..=count).map(|id| job(id, &format!("shard {id}"), "in_progress", None));
        jobs.collect::<Vec<_>>()
    };
    let repo = Repo::with([running(1)]).await;
    repo.put_jobs(1, jobs(130));
    let read = repo.read(due()).await;
    assert_eq!(find(&read, 1).known_jobs().len(), 130);

    repo.put_jobs(1, jobs(1001));
    let read = repo.read(due()).await;
    assert_eq!(find(&read, 1).jobs, None);
}

#[tokio::test(start_paused = true)]
async fn a_run_with_too_many_jobs_is_not_read_again_and_again() {
    let repo = Repo::with([running(1)]).await;
    repo.read(due()).await;
    repo.put(failed(1));
    let jobs = (1..=1001).map(|id| job(id, "shard", "completed", Some("failure")));
    repo.put_jobs(1, jobs.collect());
    let read = repo.read(due()).await;
    assert_eq!(find(&read, 1).jobs, None);
    let before = repo.asked().len();
    assert!(before > 1);

    repo.read(due()).await;
    assert_eq!(repo.asked()[before..], ["runs"]);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_comes_too_late_does_not_mean_too_many_jobs() {
    let repo = Repo::with([running(1)]).await;
    repo.read(due()).await;
    repo.put(failed(1));
    let jobs = (1..=130).map(|id| job(id, "shard", "completed", Some("failure")));
    let jobs: Vec<_> = jobs.collect();
    let path = format!("{RUNS}/1/jobs");
    let next = format!("<http://{API}{path}?page=2>; rel=\"next\"");
    let page = Reply::json(200, &json!({"jobs": jobs[..100]})).header("Link", &next);
    let late = Reply::text(200, "").after(Duration::from_secs(300));
    let rest = Reply::json(200, &json!({"jobs": jobs[100..]}));
    let both = [page.clone(), page.clone(), rest];
    for reply in [page.clone(), page, late].into_iter().chain(both) {
        repo.fake.on("GET", API, &path, reply);
    }

    let read = repo.read(due()).await;
    assert_eq!(find(&read, 1).jobs, None);
    assert!(matches!(read.trouble, Some(Failed::NoAnswer(_))));

    let read = repo.read(due()).await;
    assert_eq!(find(&read, 1).known_jobs().len(), 130);
}

#[tokio::test(start_paused = true)]
async fn a_named_run_is_read_by_itself() {
    let repo = Repo::with((1..=25).map(failed)).await;
    repo.fake.edit(|github| github.actions.delete(PAY, 3));
    let round = RunRound {
        named: vec![2, 3, 25],
        ..RunRound::default()
    };

    let read = repo.read(round).await;

    assert_eq!(read.runs.len(), 21);
    assert_eq!(find(&read, 2).state, RunState::Failed);
    let gone = RunId {
        repo: "shop/pay".into(),
        id: 3,
    };
    assert_eq!(read.gone, [gone]);
    // The list has the last one already.
    assert_eq!(repo.asked(), ["runs", "runs/2", "runs/3"]);
    assert_eq!(read.trouble, None);
}

#[tokio::test(start_paused = true)]
async fn without_the_list_nothing_is_known() {
    let repo = Repo::with([]).await;
    repo.fake
        .on("GET", API, RUNS, Reply::says(404, "Not Found"));

    let read = repo
        .try_read(RunRound {
            named: vec![1],
            ..due()
        })
        .await;

    assert_eq!(read, Err(Failed::NotFound));
    assert_eq!(repo.asked(), ["runs"], "a run isn't gone because of that");
}

#[tokio::test(start_paused = true)]
async fn what_fails_after_the_list_is_named() {
    let repo = Repo::with((1..=25).map(running)).await;
    let odd = || Reply::json(200, &json!({"message": "Something else"}));
    repo.fake.on("GET", API, &format!("{RUNS}/2"), odd());
    repo.fake.on("GET", API, &format!("{RUNS}/25/jobs"), odd());
    let round = RunRound {
        named: vec![2, 3],
        on_screen: Some(25),
        ..RunRound::default()
    };

    let read = repo.read(round).await;

    let trouble = read.trouble.clone().expect("trouble");
    assert!(matches!(trouble, Failed::Unreadable(_)), "{trouble:?}");
    // Neither gone nor empty.
    assert!(read.gone.is_empty() && !ids(&read).contains(&2));
    assert_eq!(find(&read, 25).jobs, None);
    assert!(ids(&read).contains(&3), "the others are still read");
}

#[tokio::test(start_paused = true)]
async fn nothing_more_is_asked_once_github_refuses_the_login() {
    let repo = Repo::with((1..=25).map(running)).await;
    let refused = Reply::says(401, "Bad credentials");
    repo.fake.on("GET", API, &format!("{RUNS}/2"), refused);
    let named = vec![2, 3, 4];

    let read = repo.read(RunRound { named, ..due() }).await;

    assert!(matches!(read.trouble, Some(Failed::Login(_))));
    assert_eq!(read.runs.len(), 20);
    let asked = repo.asked();
    assert!(!asked.iter().any(|x| x == "runs/3" || x.ends_with("jobs")));
}

/// Each of them can take half a minute.
#[tokio::test(start_paused = true)]
async fn two_requests_without_an_answer_end_the_round() {
    let repo = Repo::with((1..=8).map(running)).await;
    for id in 1..=8 {
        repo.break_down(&format!("{RUNS}/{id}/jobs"));
    }

    let (asked, read) = repo.jobs_asked().await;

    assert!(matches!(read.trouble, Some(Failed::NoAnswer(_))));
    assert_eq!(read.runs.len(), 8);
    assert_eq!(asked.len(), 2, "{asked:?}");
}

#[tokio::test(start_paused = true)]
async fn runs_without_an_answer_do_not_keep_out_the_others() {
    let repo = Repo::with((1..=8).map(running)).await;
    repo.break_down(&format!("{RUNS}/1/jobs"));
    repo.break_down(&format!("{RUNS}/2/jobs"));

    let mut known = BTreeSet::new();
    for _ in 0..3 {
        let (_, read) = repo.jobs_asked().await;
        let runs = read.runs.iter().filter(|run| run.jobs.is_some());
        known.extend(runs.map(|run| run.id));
        tokio::time::sleep(Duration::from_secs(120)).await;
    }

    assert_eq!(known, (3..=8).collect());
}

/// Nor the jobs of the others.
#[tokio::test(start_paused = true)]
async fn named_runs_without_an_answer_do_not_keep_out_the_others() {
    let repo = Repo::with((1..=25).map(running)).await;
    repo.break_down(&format!("{RUNS}/1"));
    repo.break_down(&format!("{RUNS}/2"));

    let mut read = Vec::new();
    for _ in 0..3 {
        let named = vec![1, 2, 3, 4];
        let round = repo.read(RunRound { named, ..due() }).await;
        assert!(round.runs.iter().any(|run| run.jobs.is_some()));
        assert!(round.gone.is_empty());
        read.extend(ids(&round));
        tokio::time::sleep(Duration::from_secs(120)).await;
    }

    assert!(read.contains(&3) && read.contains(&4), "{read:?}");
}

#[tokio::test(start_paused = true)]
async fn without_the_list_of_those_that_wait_the_newest_are_still_there() {
    let repo = Repo::with((1..=25).map(passed)).await;
    let newest = repo.read(RunRound::default()).await;
    // The list of the newest comes first.
    let next = format!("<http://{API}{RUNS}?page=2>; rel=\"next\"");
    let list = Reply::json(200, &json!({"workflow_runs": [passed(25)]}));
    repo.fake.on("GET", API, RUNS, list.header("Link", &next));
    let odd = Reply::json(200, &json!({"message": "Something else"}));
    repo.fake.on("GET", API, RUNS, odd);

    let read = repo.read(due()).await;

    assert_eq!(read.runs, newest.runs[..1]);
    assert!(matches!(read.trouble, Some(Failed::Unreadable(_))));
}

#[tokio::test(start_paused = true)]
async fn only_what_the_next_request_would_meet_again_ends_the_round() {
    let repo = Repo::with([]).await;
    let reader = Reader::new(repo.client.clone());
    let round = RunRound {
        repo: "shop/pay",
        ..RunRound::default()
    };
    let text = || "Something".to_string();
    let until = "2026-12-24T12:00:00Z".parse().expect("a time");
    for (trouble, ends) in [
        (Failed::Limit { until }, true),
        (Failed::Offline, true),
        (Failed::Login(text()), true),
        (Failed::NotSent(text()), true),
        (Failed::NoAnswer(text()), false),
        (Failed::Unreadable(text()), false),
        (Failed::NotFound, false),
    ] {
        let mut asking = Asking::new(&reader, &round).expect("a repo");
        asking.or_trouble::<()>(Err(trouble.clone()));
        assert_eq!(asking.is_over(), ends, "{trouble:?}");
    }
}

/// The answers would be much longer.
#[tokio::test(start_paused = true)]
async fn pull_requests_are_left_out_of_every_answer_with_runs() {
    let repo = Repo::with((1..=25).map(passed)).await;
    let named = vec![1];
    repo.read(RunRound { named, ..due() }).await;

    let mut seen = repo.seen();
    seen.retain(|seen| seen.url.path() != WORKFLOWS);
    assert_eq!(seen.len(), 3);
    for seen in seen {
        let query = seen.url.query().unwrap_or_default();
        assert!(query.contains("exclude_pull_requests=true"), "{}", seen.url);
    }
}

#[tokio::test(start_paused = true)]
async fn a_repo_without_an_owner_is_not_asked_for() {
    let repo = Repo::with([]).await;
    let reader = Reader::new(repo.client.clone());
    let round = RunRound {
        repo: "pay",
        ..RunRound::default()
    };

    let read = repo.runs.read(&reader, &round).await;

    assert!(matches!(read, Err(Failed::NotSent(_))), "{read:?}");
    assert_eq!(repo.asked(), Vec::<String>::new());
}
