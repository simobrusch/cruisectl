//! Snapshots that do not fit into one message, and a client that takes none.

use super::*;
use crate::domain::samples::work_views;
use crate::store::Cached;

const NOTE: &str = "Some details are too large to show.";
const MIB: usize = 1 << 20;

/// How long the longest text of each kind is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sizes {
    output: usize,
    description: usize,
    /// Of the name of a check.
    check: usize,
    /// Of the title of a pull request.
    title: usize,
}

fn save<T: Cached>(store: &mut Store, items: &[T]) {
    store.replace(items).expect("should save");
}

/// An engine that finds the demo's data with such texts in its database.
async fn with_saved(sizes: Sizes) -> Setup {
    let setup = Setup::new(0);
    let demo = &setup.jira.demo;
    let mut jira = demo
        .jira
        .fetch(&Ask::everything())
        .await
        .expect("Jira")
        .data
        .expect("data");
    let mut github = demo
        .github
        .fetch(&GitHubAsk::default())
        .await
        .expect("GitHub")
        .data
        .expect("data");
    let mut sessions = demo.agents.sessions().await.expect("agents");
    sessions[0].output = "o".repeat(sizes.output);
    jira.stories[0].description = "d".repeat(sizes.description);
    let pr = github.prs.iter_mut().find(|pr| !pr.checks.is_empty());
    let pr = pr.expect("one with checks");
    pr.checks[0].name = "c".repeat(sizes.check);
    pr.title = "t".repeat(sizes.title);

    let path = setup.folder.path().join("large.db");
    let mut store = Store::open(&path).expect("store");
    save(&mut store, &jira.stories);
    save(&mut store, &github.prs);
    save(&mut store, &github.runs);
    save(&mut store, &sessions);
    let engine = Engine::new(demo.clone(), store, true);
    let server = Server::new(engine);
    Setup { server, ..setup }
}

/// The longest text of each kind that arrived.
fn sizes(snapshot: &Snapshot) -> Sizes {
    let outputs = snapshot.sessions.iter().map(|s| s.output.len());
    let descriptions = snapshot.stories.iter().map(|s| s.description.len());
    let checks = snapshot.prs.iter().flat_map(|pr| &pr.checks);
    let titles = snapshot.prs.iter().map(|pr| pr.title.len());
    Sizes {
        check: checks.map(|check| check.name.len()).max().unwrap_or(0),
        title: titles.max().unwrap_or(0),
        output: outputs.max().unwrap_or(0),
        description: descriptions.max().unwrap_or(0),
    }
}

/// What a new client sees first. Also checks that it can stop the engine.
async fn seen(setup: &Setup) -> Snapshot {
    let (mut client, _served) = setup.connect(MIB).await;
    let Some(ToUi::Snapshot(snapshot)) = read(&mut client).await else {
        panic!("a snapshot should come first");
    };
    send(&mut client, ToEngine::Shutdown).await;
    let stopped = timeout(LIMIT, setup.server.stop.cancelled()).await;
    stopped.expect("should stop");
    *snapshot
}

/// What an agent says at its end can be long, but the user has to see what it asks.
#[tokio::test(start_paused = true)]
async fn of_a_work_only_the_words_of_its_agent_are_left_out() {
    let setup = Setup::synced().await;
    let mut works = work_views();
    let notes = works[0].last_run.as_mut().expect("notes");
    notes.words = "w".repeat(17 * MIB);
    let saved = works.clone();
    setup
        .server
        .engine
        .change(|state| state.works = Some(saved));

    let seen = seen(&setup).await;

    works[0].last_run = None;
    assert!(seen.works == Some(works), "all else is there");
    assert_eq!(seen.problems, [NOTE]);
}

#[tokio::test(start_paused = true)]
async fn only_the_outputs_are_left_out_if_that_is_enough() {
    let saved = Sizes {
        output: 17 * MIB,
        description: 2 * MIB,
        check: 1000,
        title: 1000,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    assert_eq!(sizes(&snapshot), Sizes { output: 0, ..saved });
    assert_eq!(snapshot.problems, [NOTE]);
    assert!(!snapshot.prs.is_empty(), "only the outputs are left out");
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_that_fits_is_complete() {
    let saved = Sizes {
        output: 15 * MIB,
        description: 1000,
        check: 1000,
        title: 1000,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    assert_eq!(sizes(&snapshot), saved);
    assert!(snapshot.problems.is_empty());
}

#[tokio::test(start_paused = true)]
async fn checks_and_jobs_go_before_the_pull_requests() {
    let saved = Sizes {
        output: 1000,
        description: 1000,
        check: 17 * MIB,
        title: 1000,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    let expected = Sizes {
        output: 0,
        check: 0,
        ..saved
    };
    assert_eq!(sizes(&snapshot), expected);
    assert_eq!(snapshot.problems, [NOTE]);
    assert!(snapshot.runs.iter().all(|run| run.jobs.is_none()));
    // Nobody sees the checks, so nothing may look ready.
    let had_checks = setup.now().prs.clone();
    for (pr, old) in snapshot.prs.iter().zip(had_checks) {
        assert_eq!(
            pr.clean.hides_checks(),
            !old.checks.is_empty() || old.clean.hides_checks()
        );
    }
}

#[tokio::test(start_paused = true)]
async fn pull_requests_go_before_the_stories() {
    let saved = Sizes {
        output: 1000,
        description: 1000,
        check: 1000,
        title: 17 * MIB,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    assert!(snapshot.prs.is_empty() && snapshot.runs.is_empty());
    assert_eq!(sizes(&snapshot).description, 1000);
    let too_large = "The pull requests and pipelines are too large to show.";
    assert_eq!(snapshot.problems, [NOTE, too_large]);
}

#[tokio::test(start_paused = true)]
async fn stories_that_never_fit_do_not_lock_the_client_out() {
    let description = 17 * MIB;
    let setup = with_saved(Sizes {
        description,
        ..Sizes::default()
    })
    .await;

    let snapshot = seen(&setup).await;

    assert!(snapshot.stories.is_empty() && snapshot.repos.is_empty());
    assert!(snapshot.prs.is_empty() && snapshot.runs.is_empty());
    assert_eq!(snapshot.problems, ["There is too much data to show."]);
    assert!(snapshot.is_cut, "its empty lists say nothing");
}

#[tokio::test(start_paused = true)]
async fn a_client_that_takes_no_messages_can_still_stop_the_engine() {
    let setup = Setup::synced().await;
    let (mut requests, reader) = duplex(1024);
    // The first snapshot does not fit, so the engine is stuck writing it.
    let (mut answers, writer) = duplex(64);
    let server = setup.server.clone();
    let served = tokio::spawn(async move { server.serve(reader, writer).await });
    send(&mut requests, ToEngine::Hello { protocol: PROTOCOL }).await;
    let welcome = read(&mut answers).await;
    assert!(matches!(welcome, Some(ToUi::Welcome { .. })));
    drop(answers);
    sleep(Duration::from_secs(1)).await;

    send(&mut requests, ToEngine::Shutdown).await;

    let result = timeout(LIMIT, served).await.expect("should end");
    assert!(setup.server.stop.is_cancelled());
    let result = result.expect("no panic");
    assert!(
        matches!(result, Err(ConnectionError::Frame(_))),
        "{result:?}"
    );
}
