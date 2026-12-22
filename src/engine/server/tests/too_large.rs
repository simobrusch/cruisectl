//! Snapshots that do not fit into one message, and a client that takes none.

use super::*;
use crate::store::Cached;

const NOTE: &str = "Some details are too large to show.";
const MIB: usize = 1 << 20;

/// How long the longest text of each kind is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sizes {
    patch: usize,
    log: usize,
    output: usize,
    description: usize,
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
    let mut github = demo.github.fetch().await.expect("GitHub");
    let mut sessions = demo.agents.sessions().await.expect("agents");
    let mut files = github.prs.iter_mut().flat_map(|pr| &mut pr.files);
    files.next().expect("a file").patch = "p".repeat(sizes.patch);
    github.runs[0].log_excerpt = "l".repeat(sizes.log);
    sessions[0].output = "o".repeat(sizes.output);
    jira.stories[0].description = "d".repeat(sizes.description);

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
    let files = snapshot.prs.iter().flat_map(|pr| &pr.files);
    let longest = |lengths: Vec<usize>| lengths.into_iter().max().unwrap_or(0);
    Sizes {
        patch: longest(files.map(|file| file.patch.len()).collect()),
        log: longest(snapshot.runs.iter().map(|r| r.log_excerpt.len()).collect()),
        output: longest(snapshot.sessions.iter().map(|s| s.output.len()).collect()),
        description: longest(
            snapshot
                .stories
                .iter()
                .map(|s| s.description.len())
                .collect(),
        ),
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

#[tokio::test(start_paused = true)]
async fn only_the_biggest_kind_of_detail_is_left_out() {
    let large = Sizes {
        patch: 6 * MIB,
        log: 5 * MIB,
        output: 4 * MIB,
        description: 2 * MIB,
    };
    for (saved, left) in [
        (large, Sizes { patch: 0, ..large }),
        (
            Sizes {
                log: 7 * MIB,
                ..large
            },
            Sizes { log: 0, ..large },
        ),
        (
            Sizes {
                output: 8 * MIB,
                ..large
            },
            Sizes { output: 0, ..large },
        ),
    ] {
        let setup = with_saved(saved).await;

        let snapshot = seen(&setup).await;

        assert_eq!(sizes(&snapshot), left);
        assert_eq!(snapshot.problems, [NOTE]);
        assert!(!snapshot.prs.is_empty(), "only the details are left out");
    }
}

#[tokio::test(start_paused = true)]
async fn as_many_kinds_are_left_out_as_needed() {
    let saved = Sizes {
        patch: 17 * MIB,
        log: 18 * MIB,
        output: 17 * MIB,
        description: 1,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    let none = Sizes::default();
    assert_eq!(
        (sizes(&snapshot).patch, sizes(&snapshot).log),
        (none.patch, none.log)
    );
    assert_eq!(sizes(&snapshot).output, none.output);
    assert_eq!(snapshot.problems, [NOTE]);
    assert!(!snapshot.stories.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_that_fits_is_complete() {
    let saved = Sizes {
        patch: 5 * MIB,
        log: 5 * MIB,
        output: 5 * MIB,
        description: 1000,
    };
    let setup = with_saved(saved).await;

    let snapshot = seen(&setup).await;

    assert_eq!(sizes(&snapshot), saved);
    assert!(snapshot.problems.is_empty());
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

    assert!(snapshot.stories.is_empty());
    assert_eq!(snapshot.problems, ["There is too much data to show."]);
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
