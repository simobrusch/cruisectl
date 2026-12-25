//! The pipeline runs in the rounds of the engine.

use jiff::SignedDuration;

use super::*;
use crate::domain::{Repo, Run};
use crate::github::runs::tests::{failed, job, passed, waiting, with};
use crate::ports::RunId;

fn runs_of(repo: &str) -> GitHubPart {
    GitHubPart::Runs(repo.into())
}

fn named(repo: &str, id: u64) -> RunId {
    let repo = repo.into();
    RunId { repo, id }
}

/// With this run in front of the user, which the engine then asks for by name.
fn on_screen(repo: &str, id: u64) -> GitHubAsk {
    GitHubAsk {
        on_screen: Some(ItemRef::Run(id)),
        runs: vec![named(repo, id)],
        ..next()
    }
}

fn run_ids(fetched: &GitHubFetched) -> Vec<u64> {
    let data = fetched.data.iter();
    data.flat_map(|data| &data.runs).map(|run| run.id).collect()
}

impl World {
    /// How often this was asked for, below the actions of a repo.
    fn asked_actions(&self, repo: &str, below: &str) -> usize {
        let path = format!("/repos/{repo}/actions/{below}");
        let seen = self.fake.seen().into_iter();
        let seen = seen.filter(|seen| seen.url.path() == path);
        seen.filter(|seen| !seen.url.query().is_some_and(|x| x.contains("status=")))
            .count()
    }

    fn asked_waiting(&self) -> usize {
        let seen = self.fake.seen().into_iter();
        let query = |seen: &Seen| seen.url.query().unwrap_or_default().to_string();
        seen.filter(|seen| query(seen).contains("status=waiting"))
            .count()
    }

    fn breaks_runs(&self, repo: &str, reply: Reply) {
        let path = format!("/repos/{repo}/actions/runs");
        self.fake.on("GET", API, &path, reply);
    }

    /// One round of the engine.
    async fn round(&self, hub: &mut Hub) {
        let ask = hub.next_ask(Timestamp::now());
        let fetched = self.fetch(&ask).await;
        hub.take(&ask, fetched, Timestamp::now()).expect("data");
    }
}

#[tokio::test(start_paused = true)]
async fn the_runs_come_with_the_pull_requests() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/pay", failed(1));

    let fetched = world.fetch(&whole()).await;

    assert_eq!((run_ids(&fetched), &fetched.missing), (vec![1], &vec![]));
    assert_eq!(fetched.problems, [""; 0]);
    let mut hub = Hub::default();
    hub.take(&whole(), fetched, Timestamp::now()).expect("data");
    let is_read = |repo: &Repo| repo.synced_at.is_some();
    assert!(hub.data.repos.iter().all(is_read), "{:?}", hub.data.repos);
}

#[tokio::test(start_paused = true)]
async fn each_part_has_its_own_pause() {
    let world = World::new(&SHOP[..1], &[7]).await;
    // More than the list has, so that old ones may wait.
    for id in 1..=25 {
        world.run("shop/pay", passed(id));
    }
    world.run("shop/pay", running(30));
    world.fetch(&whole()).await;

    // The first round and ten minutes.
    for _ in 0..30 {
        after(20).await;
        world.fetch(&next()).await;
    }

    assert_eq!(world.asked_actions("shop/pay", "runs"), 11);
    assert_eq!(world.asked_actions("shop/pay", "runs/30/jobs"), 11);
    assert_eq!(world.asked_waiting(), 6);
    assert_eq!(world.asked_actions("shop/pay", "workflows"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_run_on_the_screen_is_read_every_time() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/pay", failed(1));
    world.run("shop/pay", running(2));
    world.fake.edit(|github| {
        let job = job(5, "test", "completed", Some("failure"));
        github.actions.put_jobs(1, vec![job]);
    });
    world.fetch(&whole()).await;

    for _ in 0..2 {
        after(20).await;
        let fetched = world.fetch(&on_screen("shop/pay", 1)).await;

        let runs = fetched.data.expect("data").runs;
        let run = runs.iter().find(|run| run.id == 1).expect("the run");
        let jobs = run.jobs.as_deref().expect("its jobs");
        assert_eq!(jobs[0].steps.len(), 1);
        // The pull requests keep their own pause.
        assert!(fetched.missing.contains(&prs_of("shop/pay")));
    }
    assert_eq!(world.asked_actions("shop/pay", "runs"), 3);
    assert_eq!(world.asked_actions("shop/web", "runs"), 3, "the list too");
    assert_eq!(world.asked_actions("shop/pay", "runs/2/jobs"), 1);

    // These rounds don't put off the minute after which all jobs are read.
    after(20).await;
    world.fetch(&on_screen("shop/pay", 1)).await;
    assert_eq!(world.asked_actions("shop/pay", "runs/2/jobs"), 2);
}

#[tokio::test(start_paused = true)]
async fn whoever_syncs_by_hand_gets_the_runs_at_once() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;

    world.cloud.try_login_again();
    world.fetch(&next()).await;

    assert_eq!(world.asked_actions("shop/pay", "runs"), 2);
}

/// Those of the list can be more than one page, and an old one may still wait.
#[tokio::test(start_paused = true)]
async fn a_list_of_runs_with_more_behind_it_is_cut() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.run("shop/pay", waiting(1));
    for id in 2..=30 {
        world.run("shop/pay", passed(id));
    }
    let mut hub = Hub::default();

    world.round(&mut hub).await;

    let known = |hub: &Hub, id| hub.data.runs.iter().any(|run: &Run| run.id == id);
    assert!(known(&hub, 1), "it waits for somebody");
    // The next list isn't asked for old ones, and says nothing about it.
    after(65).await;
    let ask = next();
    let fetched = world.fetch(&ask).await;
    assert_eq!(fetched.cut, [runs_of("shop/pay")]);
    assert!(!run_ids(&fetched).contains(&1));
    hub.take(&ask, fetched, Timestamp::now()).expect("data");
    assert!(known(&hub, 1));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_github_does_not_have_is_gone() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;

    let fetched = world.fetch(&on_screen("shop/pay", 99)).await;

    assert_eq!(fetched.gone, [GitHubItem::Run(named("shop/pay", 99))]);
    assert_eq!(fetched.problems, [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_run_of_a_repo_that_left_the_settings_is_not_asked_for() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/web", running(1));
    world.cloud.watch(vec!["shop/pay".into()], Vec::new());

    let ask = on_screen("shop/web", 1);
    let fetched = world.fetch(&ask).await;

    assert_eq!(run_ids(&fetched), [0; 0]);
    assert_eq!(world.asked_actions("shop/web", "runs"), 0);
    assert_eq!(world.asked_actions("shop/web", "runs/1"), 0);
}

/// The engine has forgotten its runs in the meantime.
#[tokio::test(start_paused = true)]
async fn a_repo_that_comes_back_into_the_settings_is_read_at_once() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/web", failed(1));
    world.fetch(&whole()).await;
    world.cloud.watch(vec!["shop/pay".into()], Vec::new());
    world.fetch(&next()).await;
    let both = SHOP[..2].iter().map(ToString::to_string).collect();
    world.cloud.watch(both, Vec::new());

    let fetched = world.fetch(&next()).await;

    assert!(run_ids(&fetched).contains(&1), "{fetched:?}");
}

/// Such as with a token that may read no actions there.
#[tokio::test(start_paused = true)]
async fn a_repo_whose_runs_can_not_be_read_hides_no_others() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/web", passed(3));
    world.breaks_runs("shop/pay", Reply::says(404, "Not Found"));
    let mut hub = Hub::default();
    let ask = hub.next_ask(Timestamp::now());

    let fetched = world.fetch(&ask).await;

    assert_eq!(ids(&fetched), ["shop/pay#7", "shop/web#7"]);
    assert_eq!(run_ids(&fetched), [3]);
    assert_eq!(fetched.missing, [runs_of("shop/pay")]);
    let problem = "shop/pay: The pipeline runs couldn't be read. \
                   Not found, or your login may not see it.";
    assert_eq!(fetched.problems, [problem]);
    hub.take(&ask, fetched, Timestamp::now()).expect("data");
    let read: Vec<_> = hub
        .data
        .repos
        .iter()
        .map(|x| x.synced_at.is_some())
        .collect();
    assert_eq!(read, [false, true]);
    assert!(hub.data.repos.iter().all(|repo| repo.knows_prs));

    // The engine forgets the problems of each round, and it's still there.
    after(20).await;
    assert_eq!(world.fetch(&next()).await.problems, [problem]);
}

#[tokio::test(start_paused = true)]
async fn what_is_wrong_with_a_repo_is_told_once() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let hidden = Reply::graph(&json!({"repository": null}), &[("NOT_FOUND", "repository")]);
    world.breaks("shop/pay", hidden);
    world.breaks_runs("shop/pay", Reply::says(404, "Not Found"));

    let fetched = world.fetch(&whole()).await;

    let problem = "shop/pay: Not found, or your login may not see it.";
    assert_eq!(fetched.problems, [problem]);
}

#[tokio::test(start_paused = true)]
async fn a_part_of_the_runs_that_fails_is_named() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.run("shop/pay", running(1));
    let path = "/repos/shop/pay/actions/runs/1/jobs";
    world.fake.on("GET", API, path, Reply::says(403, "No."));

    let fetched = world.fetch(&whole()).await;

    assert_eq!((run_ids(&fetched), &fetched.missing), (vec![1], &vec![]));
    let [problem] = &fetched.problems[..] else {
        panic!("{:?}", fetched.problems)
    };
    let text = "shop/pay: Some of the pipeline runs couldn't be read. ";
    assert!(problem.starts_with(text), "{problem}");
}

/// Each of them has to be asked for by name, since they are behind the newest 20.
#[tokio::test(start_paused = true)]
async fn a_hundred_old_failures_cost_little() {
    let world = World::new(&SHOP, &[7]).await;
    let (began, now) = (Instant::now(), Timestamp::now());
    let clock = || now + SignedDuration::try_from(began.elapsed()).expect("short");
    let mut hub = Hub::default();
    let round = async |hub: &mut Hub| {
        let ask = hub.next_ask(clock());
        let fetched = world.fetch(&ask).await;
        hub.take(&ask, fetched, clock()).expect("data");
    };
    let at = now.to_string();
    let put = |id: u64, run: Value| {
        let repo = SHOP[usize::try_from(id % 5).expect("small")];
        let at = json!({"created_at": at, "run_started_at": at, "updated_at": at});
        world.run(repo, with(run, at));
    };
    (1..=100).for_each(|id| put(id, failed(id)));
    round(&mut hub).await;
    (101..=225).for_each(|id| put(id, passed(id)));
    after(65).await;
    round(&mut hub).await;
    assert_eq!(hub.data.runs.len(), 200, "20 of each kind in each repo");
    let before = world.fake.seen().len();

    for _ in 0..180 {
        after(20).await;
        round(&mut hub).await;
    }

    let seen = world.fake.seen();
    let runs = seen[before..].iter().filter(|seen| {
        let path = seen.url.path();
        path.contains("/actions/runs/") && !path.ends_with("/jobs")
    });
    let runs = runs.count();
    assert!((500..=700).contains(&runs), "{runs} of 5,000");
}

/// GitHub has the runs, but refuses to list their jobs for as long as they are there.
#[tokio::test(start_paused = true)]
async fn a_hundred_reruns_without_jobs_cost_little() {
    let world = World::new(&SHOP, &[7]).await;
    for id in 1..=100 {
        let repo = SHOP[usize::try_from(id % 5).expect("small")];
        world.run(repo, with(failed(id), json!({"run_attempt": 2})));
        let jobs = format!("/repos/{repo}/actions/runs/{id}/jobs");
        world
            .fake
            .on("GET", API, &jobs, Reply::says(404, "Not Found"));
    }

    world.fetch(&whole()).await;
    for _ in 0..180 {
        after(20).await;
        world.fetch(&next()).await;
    }

    let seen = world.fake.seen();
    let jobs = seen
        .iter()
        .filter(|seen| seen.url.path().ends_with("/jobs"));
    let jobs = jobs.count();
    assert!((100..=700).contains(&jobs), "{jobs} of 5,000");
}

/// The engine gives up after 5 minutes, and the pull requests would be lost too.
#[tokio::test(start_paused = true)]
async fn runs_without_an_answer_do_not_lose_the_pull_requests() {
    let world = World::new(&SHOP, &[7]).await;
    for (repo, id) in SHOP.iter().zip(1..) {
        world.run(repo, running(id));
        let path = format!("/repos/{repo}/actions/runs");
        let never = Reply::json(200, &json!({})).after(Duration::from_secs(3_600));
        world.fake.on("GET", API, &path, never);
    }
    let started = Instant::now();

    let fetched = world.fetch(&whole()).await;

    assert!(started.elapsed() < Duration::from_secs(5 * 60));
    assert_eq!(ids(&fetched).len(), 5);
    let missing = |repo: &&str| fetched.missing.contains(&runs_of(repo));
    assert_eq!(SHOP.iter().filter(|repo| missing(repo)).count(), 5);
}

/// One repo alone can take that long, although each answer comes in time.
#[tokio::test(start_paused = true)]
async fn slow_answers_about_one_repo_do_not_lose_the_pull_requests() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let slowly = |below: String, reply: Reply| {
        let path = format!("/repos/shop/pay/actions/runs/{below}");
        let slow = reply.after(Duration::from_secs(19));
        world.fake.on("GET", API, &path, slow);
    };
    for id in 1..=10 {
        world.run("shop/pay", running(id));
        let jobs = json!({"total_count": 0, "jobs": []});
        slowly(format!("{id}/jobs"), Reply::json(200, &jobs));
    }
    let old = 101..=108;
    for id in old.clone() {
        slowly(id.to_string(), Reply::says(404, "Not Found"));
    }
    let ask = GitHubAsk {
        runs: old.map(|id| named("shop/pay", id)).collect(),
        ..whole()
    };
    let started = Instant::now();

    let fetched = world.fetch(&ask).await;

    let took = started.elapsed();
    assert!(took < Duration::from_secs(5 * 60), "{took:?}");
    assert_eq!(ids(&fetched), ["shop/pay#7"]);
    assert_eq!(run_ids(&fetched).len(), 10);
}

/// A round has time for two of these repos only.
#[tokio::test(start_paused = true)]
async fn the_run_on_the_screen_comes_before_slow_repos() {
    let world = World::new(&SHOP, &[7]).await;
    for repo in SHOP {
        let list = Reply::json(200, &json!({"total_count": 0, "workflow_runs": []}));
        world.breaks_runs(repo, list.after(Duration::from_secs(9)));
    }
    let last = SHOP[4];
    world.run(last, failed(1));
    let started = Instant::now();

    let fetched = world.fetch(&on_screen(last, 1)).await;

    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(run_ids(&fetched), [1]);
    let missing = |repo: &&&str| fetched.missing.contains(&runs_of(repo));
    assert_eq!(SHOP.iter().filter(missing).count(), 3);
}

/// The next round has time for the runs, and until then nothing is wrong.
#[tokio::test(start_paused = true)]
async fn runs_that_nobody_had_time_for_are_not_called_unreadable() {
    let world = World::new(&SHOP[..1], &(1..=20).collect::<Vec<_>>()).await;
    world.run("shop/pay", passed(1));
    world.edit(|shop| {
        let one = json!({"owner": "shop", "name": "pay", "number": 1});
        shop.one = Some(shop.one(&one).after(Duration::from_secs(13)));
    });
    let ask = GitHubAsk {
        changed: (1..=20).map(|number| id("shop/pay", number)).collect(),
        ..whole()
    };

    let fetched = world.fetch(&ask).await;

    assert_eq!(fetched.problems, [""; 0]);
    assert!(fetched.missing.contains(&runs_of("shop/pay")));
    assert_eq!(world.asked_actions("shop/pay", "runs"), 0);
    after(20).await;
    assert_eq!(run_ids(&world.fetch(&next()).await), [1]);
}

/// The engine gives up 5 minutes after the start of the round, and not after that
/// of the runs.
#[tokio::test(start_paused = true)]
async fn slow_pull_requests_and_slow_runs_end_in_time_together() {
    let world = World::new(&SHOP[..1], &(1..=15).collect::<Vec<_>>()).await;
    world.edit(|shop| {
        let one = json!({"owner": "shop", "name": "pay", "number": 1});
        shop.one = Some(shop.one(&one).after(Duration::from_secs(13)));
    });
    for id in 1..=10 {
        world.run("shop/pay", running(id));
        let path = format!("/repos/shop/pay/actions/runs/{id}/jobs");
        let jobs = Reply::json(200, &json!({"total_count": 0, "jobs": []}));
        let slow = jobs.after(Duration::from_secs(19));
        world.fake.on("GET", API, &path, slow);
    }
    let ask = GitHubAsk {
        changed: (1..=15).map(|number| id("shop/pay", number)).collect(),
        ..whole()
    };
    let started = Instant::now();

    let fetched = world.fetch(&ask).await;

    let took = started.elapsed();
    assert!(took > Duration::from_secs(3 * 60), "{took:?}");
    assert!(took < Duration::from_secs(5 * 60), "{took:?}");
    assert_eq!(run_ids(&fetched).len(), 10);
}

/// Many slow pull requests must not keep out the runs either.
#[tokio::test(start_paused = true)]
async fn slow_pull_requests_leave_time_for_the_runs() {
    let world = World::new(&SHOP[..3], &[7]).await;
    for repo in &SHOP[..3] {
        let list = world
            .edit(|shop| shop.list(&json!({"owner": "shop", "name": &repo[5..], "first": 10})));
        world.breaks(repo, list.after(Duration::from_secs(9)));
        world.run(repo, passed(repo.len() as u64));
    }

    let fetched = world.fetch(&whole()).await;

    assert_eq!(fetched.missing, [prs_of("shop/api")]);
    let repos = fetched.data.expect("data").repos;
    let unknown = repos.iter().filter(|repo| !repo.knows_prs);
    let unknown: Vec<_> = unknown.map(|repo| &repo.id).collect();
    assert_eq!(unknown, ["shop/api"], "it never said which there are");
}

/// The limits of the two ways to ask are separate, so one says nothing about the
/// other.
#[tokio::test(start_paused = true)]
async fn a_limit_for_the_runs_spares_the_pull_requests() {
    let world = World::new(&SHOP[..2], &[7]).await;
    let refused = Reply::says(403, "API rate limit exceeded for user ID 101.");
    world.breaks_runs("shop/pay", refused.left("core", 0, 1_200));

    let fetched = world.fetch(&whole()).await;

    assert_eq!(ids(&fetched), ["shop/pay#7", "shop/web#7"]);
    let [problem] = &fetched.problems[..] else {
        panic!("{:?}", fetched.problems)
    };
    assert!(problem.contains("GitHub is busy."), "{problem}");
    assert_eq!(world.asked_actions("shop/web", "runs"), 0, "it's the same");
}

#[tokio::test(start_paused = true)]
async fn a_refused_login_ends_the_round() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;
    after(25).await;
    world.fake.edit(|data| data.expire("ghp_made-up-by-alex"));

    // It's too early for the pull requests, so only the runs can notice it.
    let fetched = world.cloud.fetch(&on_screen("shop/pay", 1)).await;

    let is_login = matches!(fetched, Err(PortError::Login { .. }));
    assert!(is_login, "{fetched:?}");
}

/// The others would only take the same time to find it out.
#[tokio::test(start_paused = true)]
async fn a_lost_network_ends_the_round() {
    let world = World::new(&SHOP[..1], &[7]).await;
    // After this last answer, there is no open connection left to use.
    let none = Reply::json(200, &json!({"total_count": 0, "workflows": []}));
    let workflows = "/repos/shop/pay/actions/workflows";
    world.fake.on("GET", API, workflows, none.without_length());
    world.fetch(&whole()).await;
    after(25).await;
    world.fake.disappear();

    let fetched = world.cloud.fetch(&on_screen("shop/pay", 1)).await;

    assert!(matches!(fetched, Err(PortError::Offline)), "{fetched:?}");
}

#[tokio::test(start_paused = true)]
async fn little_that_is_left_is_for_the_run_on_the_screen() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.run("shop/pay", failed(1));
    let list = json!({"total_count": 0, "workflow_runs": []});
    let list = |left| Reply::json(200, &list).left("core", left, 3_000);
    world.breaks_runs("shop/web", list(1_000));
    world.breaks_runs("shop/web", list(100));
    world.fetch(&whole()).await;

    after(65).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked_actions("shop/web", "runs"), 1, "twice as long");
    after(65).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked_actions("shop/web", "runs"), 2);

    let (pay, web) = ("shop/pay", "shop/web");
    let before = world.asked_actions(pay, "runs");
    after(300).await;
    let fetched = world.fetch(&on_screen(pay, 1)).await;

    assert_eq!(run_ids(&fetched), [1]);
    assert_eq!(world.asked_actions(pay, "runs"), before + 1);
    assert_eq!(world.asked_actions(web, "runs"), 2);
    let problem = "Most of what GitHub allows per hour is used up. \
                   The pipeline runs are read again later.";
    assert_eq!(fetched.problems, [problem]);
}

#[tokio::test(start_paused = true)]
async fn with_little_left_the_jobs_of_reruns_wait() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let runs = (1..=5).map(|id| with(failed(id), json!({"run_attempt": 2})));
    let list = json!({"total_count": 5, "workflow_runs": runs.collect::<Vec<_>>()});
    let list = |left| Reply::json(200, &list).left("core", left, 3_000);
    let (pay, none) = ("shop/pay", json!({"total_count": 0, "workflow_runs": []}));
    world.breaks_runs(pay, Reply::json(200, &none).left("core", 100, 3_000));
    world.breaks_runs(pay, list(100));
    world.breaks_runs(pay, list(4_900));
    world.fetch(&whole()).await;
    let others = || (2..=5).map(|id| world.asked_actions(pay, &format!("runs/{id}/jobs")));

    after(20).await;
    let fetched = world.fetch(&on_screen(pay, 1)).await;
    assert_eq!(run_ids(&fetched).len(), 5);
    assert_eq!(world.asked_actions(pay, "runs/1/jobs"), 1);
    assert_eq!(others().sum::<usize>(), 0);

    // The hour is over.
    after(3_100).await;
    world.fetch(&next()).await;
    assert_eq!(others().collect::<Vec<_>>(), [1, 1, 1, 1]);
}

/// Whoever lost an answer needs the jobs of ended runs again, also if the next
/// answer has none.
#[tokio::test(start_paused = true)]
async fn after_a_lost_answer_the_jobs_are_read_anew() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.run("shop/pay", running(1));
    world.fetch(&whole()).await;
    world.run("shop/pay", failed(1));
    after(65).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked_actions("shop/pay", "runs/1/jobs"), 2);

    // The engine didn't get that one, and the next fails.
    let broken = "/repos/shop/pay/actions/workflows";
    world.run("shop/pay", with_workflow(running(2), 8));
    world.fake.on("GET", API, broken, Reply::says(404, "No."));
    after(20).await;
    let failed = world.fetch(&whole()).await;
    assert_eq!(failed.missing, [runs_of("shop/pay")]);

    world.run("shop/pay", with_workflow(running(2), 7));
    after(65).await;
    let fetched = world.fetch(&next()).await;

    let runs = fetched.data.expect("data").runs;
    let run = runs.iter().find(|run| run.id == 1).expect("the run");
    assert!(run.jobs.is_some());
}

fn with_workflow(mut run: Value, id: u64) -> Value {
    run["workflow_id"] = json!(id);
    run
}
