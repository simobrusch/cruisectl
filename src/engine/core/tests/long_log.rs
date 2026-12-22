//! Actions that run while many others come and go, and those that need no call.

use super::fake::after;
use super::noted::{UNKNOWN, rows};
use super::*;
use crate::domain::Stage;
use crate::engine::failure::Failure;

/// Refused actions, each with a line.
async fn fill_the_log(t: &Setup, count: usize) {
    for number in 0..count {
        t.act(move_to(&format!("PAY-9{number:03}"), "Done")).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_running_action_stays_on_the_log() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;

    fill_the_log(&t, 105).await;

    let log = t.now().log.clone();
    let last = log.last().expect("a line");
    assert_eq!(last.target.as_deref(), Some("PAY-142"));
    assert_eq!((log.len(), last.stage), (100, Stage::Sent));

    task.await.expect("act");

    let log = t.now().log.clone();
    let last = log.last().expect("a line");
    assert_eq!(last.target.as_deref(), Some("PAY-142"), "in its place");
    assert_eq!(last.result, "ok");
}

#[tokio::test(start_paused = true)]
async fn an_old_open_action_is_closed_too() {
    let t = synced_engine().await;
    t.fake.on_change(after(10));
    t.start(move_to("PAY-142", "Done")).await;
    fill_the_log(&t, 205).await;
    t.engine.saved().await;

    let next = Engine::new(t.fake.ports(), open_store(&t.dir), true);

    let rows = rows(&t);
    assert_eq!(rows.len(), 207);
    let closed = rows.last().expect("a row");
    assert_eq!((closed.id, closed.result.as_str()), (rows[0].id, UNKNOWN));
    // It is older than all that the log shows.
    let log = next.subscribe().borrow().log.clone();
    assert_eq!(log.len(), 100);
    assert!(log.iter().all(|line| line.id.is_none()));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_change_must_not_be_sent() {
    let t = synced_engine().await;

    let noted = t.engine.note(999).await;

    assert!(matches!(noted, Err(Failure::NotSent)), "{noted:?}");
}

#[tokio::test(start_paused = true)]
async fn a_rank_that_needs_no_call_is_not_logged_as_sent() {
    let t = synced_engine().await;
    let names = t.ranked(Some(43));
    let (alone, others) = names.split_first().expect("a story");
    for name in others {
        t.elsewhere(set_sprint(&[name], None)).await;
    }
    t.engine.sync().await;
    assert_eq!(t.ranked(Some(43)), std::slice::from_ref(alone));

    let outcome = t.act(rank(alone, None)).await;

    assert_eq!(outcome, done(&format!("Moved {alone} to the end.")));
    assert!(t.fake.changes().is_empty());
    t.engine.saved().await;
    let rows = rows(&t);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].stage, rows[0].id), (Stage::Finished, None));
}
