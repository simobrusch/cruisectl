//! The log keeps its promise during pauses, after a new login and for changes
//! that wait.

use jiff::{SignedDuration, Timestamp};

use super::fake::{Reply, after, failing};
use super::noted::{rows, watched_engine};
use super::*;
use crate::domain::{LogEntry, Stage};
use crate::jira::refused;
use crate::ports::LoginProblem;

fn busy() -> Reply {
    let until = Timestamp::now() + SignedDuration::from_secs(60);
    failing(PortError::Busy { until })
}

#[tokio::test(start_paused = true)]
async fn a_change_is_noted_first_whatever_became_of_the_syncs() {
    let (t, witness) = watched_engine().await;
    let mut expected = Vec::new();

    t.fake.on_fetch(busy());
    t.sync_by_hand().await;
    assert_eq!(t.now().pauses.len(), 1);
    t.act(move_to("PAY-142", "Done")).await;
    expected.push(("move to Done", "PAY-142"));

    wait_ms(61_000).await;
    t.fake.on_fetch(failing(refused(LoginProblem::Rejected)));
    t.sync_by_hand().await;
    t.engine.forget_rejection(Feed::Jira);
    t.act(move_to("PAY-151", "Done")).await;
    expected.push(("move to Done", "PAY-151"));

    t.fake.on_change(after(5));
    let first = t.start(rank("PAY-155", None)).await;
    let waiting = t.start(rank("PAY-157", None)).await;
    first.await.expect("act");
    waiting.await.expect("act");
    expected.push(("move to the end", "PAY-155"));
    expected.push(("move to the end", "PAY-157"));

    let seen = witness.seen.lock().expect("lock").clone();
    assert_eq!(seen.len(), expected.len());
    for (log, (what, name)) in seen.iter().zip(expected) {
        let is_noted = |entry: &LogEntry| {
            entry.stage == Stage::Sent
                && entry.what == what
                && entry.target.as_deref() == Some(name)
        };
        assert!(log.iter().any(is_noted), "{name}: {log:?}");
    }
}

/// Jira may have a new last story. So the next one is not sent, and neither the
/// screen nor the disk says that it was.
#[tokio::test(start_paused = true)]
async fn what_waited_for_an_unclear_end_is_logged_as_not_sent() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        wait: Duration::from_secs(1),
        takes: 1,
        ..failing(PortError::Other("Odd.".into()))
    });
    t.fake.on_fetch(busy());
    let first = t.start(rank("PAY-155", None)).await;
    let next = t.start(rank("PAY-157", None)).await;
    // Then only the log can tell.
    t.engine.forget_client(t.me);

    first.await.expect("act");

    let text = "PAY-157: the next change wasn't sent, because the one before it wasn't confirmed.";
    assert_eq!(next.await.expect("act"), failed(text));
    t.engine.saved().await;
    assert_eq!(t.fake.changes().len(), 1);
    let shown = t.now().log.clone();
    let line = shown.iter().find(|line| line.result == text);
    let line = line.expect("a line");
    assert_eq!((line.id, line.stage), (None, Stage::Finished));
    let saved = rows(&t);
    let of_next = saved
        .iter()
        .filter(|entry| entry.target.as_deref() == Some("PAY-157"));
    assert_eq!(of_next.collect::<Vec<_>>(), [line]);
}

/// The disk is slow, so the engine stops after the change was noted and before
/// Jira got it.
#[tokio::test(start_paused = true)]
async fn a_noted_change_that_is_not_sent_is_closed() {
    let t = synced_engine().await;
    let disk = t.engine.lock().store.clone();
    disk.be_slow(Duration::from_secs(1));
    let moving = t.start(rank("PAY-155", None)).await;
    assert_eq!(t.now().log[0].stage, Stage::Sent);

    t.engine.give_up_running();

    let text = "This wasn't sent to Jira. Nothing was changed.";
    let outcome = moving.await.expect("act");
    t.engine.saved().await;
    assert!(t.fake.changes().is_empty());
    let line = t.now().log[0].clone();
    assert_eq!(line.stage, Stage::Finished);
    assert_eq!(outcome, failed(&line.result));
    assert_eq!(outcome, failed(text));
    let stages: Vec<Stage> = rows(&t).iter().map(|entry| entry.stage).collect();
    assert_eq!(stages, [Stage::Sent, Stage::Finished]);
}
