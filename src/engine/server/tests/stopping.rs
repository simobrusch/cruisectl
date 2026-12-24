//! What a stop does to running actions and to clients.

use super::*;

const UNCLEAR: &str =
    "PAY-155: Jira didn't answer, so it's unclear whether this worked. Sync to check.";

/// What the database has once the engine is gone.
fn saved_log(setup: &Setup) -> Vec<String> {
    let store = Store::open(&setup.folder.path().join("test.db")).expect("store");
    let log = store.recent_log(100).expect("read the log");
    log.items.into_iter().map(|entry| entry.result).collect()
}

/// A client with a running move that Jira has not answered.
async fn moving(setup: &Setup) -> DuplexStream {
    let (mut client, _served) = setup.connect(1 << 20).await;
    send(&mut client, act(1, move_to("In Progress"))).await;
    until_pending(setup, true).await;
    client
}

/// Everything until the connection ends: the last snapshot, the outcomes and
/// whether `Bye` came last.
async fn rest(client: &mut DuplexStream) -> (Snapshot, Vec<ActionOutcome>, bool) {
    let (mut last, mut outcomes, mut bye) = (None, Vec::new(), false);
    while let Some(message) = read(client).await {
        assert!(!bye, "nothing comes after Bye");
        match message {
            ToUi::Snapshot(snapshot) => last = Some(*snapshot),
            ToUi::Outcome { outcome, .. } => outcomes.push(outcome),
            ToUi::CanUndo(_)
            | ToUi::Synced(_)
            | ToUi::Details { .. }
            | ToUi::NewStory { .. }
            | ToUi::Look { .. } => {}
            ToUi::Bye => bye = true,
            other => panic!("unexpected: {other:?}"),
        }
    }
    (last.expect("a snapshot"), outcomes, bye)
}

#[tokio::test(start_paused = true)]
async fn a_change_may_finish_in_time() {
    let setup = Setup::synced().await;
    let mut client = moving(&setup).await;
    let (mut idle, _served) = setup.connect(1 << 20).await;
    let start = Instant::now();
    let answer = async {
        sleep(Duration::from_secs(15)).await;
        setup.jira.moves.add_permits(1);
    };

    tokio::join!(setup.server.close(), answer);

    assert_eq!(start.elapsed().as_secs(), 15);
    let (last, outcomes, bye) = rest(&mut client).await;
    assert!(
        matches!(outcomes[..], [ActionOutcome::Done(_)]),
        "{outcomes:?}"
    );
    assert_eq!((column(&last), bye), ("In Progress", true));
    // Who only watches gets to see the end too.
    let (last, outcomes, bye) = rest(&mut idle).await;
    assert_eq!(
        (column(&last), outcomes.len(), bye),
        ("In Progress", 0, true)
    );
    assert!(last.pending.is_empty());
    assert_eq!(saved_log(&setup), ["ok"]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_waits_is_not_sent_any_more() {
    let setup = Setup::synced().await;
    let mut client = moving(&setup).await;
    send(&mut client, act(2, move_to("In Review"))).await;
    let mut updates = setup.server.engine.subscribe();
    let shown = updates.wait_for(|s| column(s) == "In Review");
    timeout(LIMIT, shown).await.expect("shown").expect("open");
    let answer = async {
        sleep(Duration::from_secs(5)).await;
        setup.jira.moves.add_permits(2);
    };

    tokio::join!(setup.server.close(), answer);

    let (last, outcomes, bye) = rest(&mut client).await;
    let dropped = "PAY-155: the last change wasn't sent to Jira.";
    assert_eq!(outcomes[0], ActionOutcome::Failed(dropped.into()));
    assert!(matches!(outcomes[1..], [ActionOutcome::Done(_)]));
    assert_eq!((column(&last), bye), ("In Progress", true));
    assert_eq!(saved_log(&setup), ["ok"]);
}

/// Jira first does not answer the move and then not the question after it.
#[tokio::test(start_paused = true)]
async fn a_change_that_is_never_answered_ends_as_unclear() {
    let setup = Setup::synced().await;
    setup.jira.fetches_hang.store(true, Ordering::SeqCst);
    let mut client = moving(&setup).await;
    sleep(Duration::from_secs(5)).await;
    let start = Instant::now();

    setup.server.close().await;

    assert_eq!(start.elapsed(), CALL_LIMIT);
    assert_eq!(saved_log(&setup), [UNCLEAR]);
    let (last, outcomes, bye) = rest(&mut client).await;
    assert_eq!(outcomes, [ActionOutcome::Failed(UNCLEAR.into())]);
    assert!(last.pending.is_empty());
    assert!(bye);
}

#[tokio::test(start_paused = true)]
async fn a_change_whose_client_left_is_waited_for_too() {
    let setup = Setup::synced().await;
    drop(moving(&setup).await);
    let start = Instant::now();
    let answer = async {
        sleep(Duration::from_secs(15)).await;
        setup.jira.moves.add_permits(1);
    };

    tokio::join!(setup.server.close(), answer);

    assert_eq!(start.elapsed().as_secs(), 15);
    assert_eq!(saved_log(&setup), ["ok"]);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_reads_nothing_gets_three_seconds() {
    let setup = Setup::synced().await;
    let (_stuck, _served) = setup.connect(64).await;
    let start = Instant::now();

    setup.server.close().await;

    assert_eq!(start.elapsed().as_secs(), 3);
}

#[tokio::test(start_paused = true)]
async fn the_longest_stop_keeps_its_limit() {
    let setup = Setup::synced().await;
    setup.jira.fetches_hang.store(true, Ordering::SeqCst);
    let mut client = moving(&setup).await;
    let (_stuck, _served) = setup.connect(64).await;
    sleep(Duration::from_secs(5)).await;
    let start = Instant::now();

    let ((), (_, outcomes, bye)) = tokio::join!(setup.server.close(), rest(&mut client));

    assert_eq!(start.elapsed(), LONGEST_CLOSE);
    assert_eq!(outcomes, [ActionOutcome::Failed(UNCLEAR.into())]);
    assert!(bye, "the stuck client holds up nobody");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_taken_after_the_request_to_stop() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let (mut other, _served) = setup.connect(1 << 20).await;
    // Both are there before the engine looks.
    send(&mut client, ToEngine::Shutdown).await;
    send(&mut client, act(1, rank_last())).await;
    setup.server.stop.cancelled().await;
    send(&mut other, act(1, rank_last())).await;

    setup.server.close().await;

    for client in [&mut client, &mut other] {
        let (_, outcomes, bye) = rest(client).await;
        assert_eq!((outcomes.len(), bye), (0, true));
    }
    assert!(saved_log(&setup).is_empty());
}

#[tokio::test(start_paused = true)]
async fn someone_who_is_just_connecting_is_sent_away() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.open(1024);
    let start = Instant::now();

    setup.server.close().await;

    assert_eq!(read(&mut client).await, None);
    assert_eq!(start.elapsed(), Duration::ZERO);
}
