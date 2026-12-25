//! An undo of a plan while Jira's lists lag, as the user sees it.

use std::time::Duration;

use tokio::time::{sleep, timeout};

use super::together::{Together, backlog};
use super::*;
use crate::domain::Action;
use crate::protocol::ActionOutcome::{self, Done, Failed};

const PUT_BACK: &str = "Undone: moved PAY-5 to the backlog.";

/// Plans PAY-5, undoes that while the lists lag, and calls `meanwhile` once the
/// undo has to wait: the story is in its old list again, but the list doesn't
/// show it, so nobody can tell what is beside it.
async fn undo_with(meanwhile: impl AsyncFnOnce(&Together)) -> (Together, ActionOutcome) {
    let t = Together::with(backlog()).await;
    let plan = Action::SetSprint {
        keys: vec![key(5)],
        sprint: Some(2),
    };
    assert!(matches!(t.act(plan).await, Done(_)));
    t.fake.edit(|data| data.writes.lags = true);
    let waiting = async {
        let mut updates = t.engine.subscribe();
        let waits = updates.wait_for(|now| now.putting_back == [key(5)]);
        let limit = Duration::from_secs(30);
        let found = timeout(limit, waits).await.map(|_| ());
        found.expect("should wait");
        // Between two tries.
        sleep(Duration::from_millis(2_500)).await;
        meanwhile(&t).await;
    };
    let (undone, ()) = tokio::join!(t.act(t.latest_undo()), waiting);
    (t, undone)
}

/// Without the second look at an order that is in doubt, which comes later.
async fn read_once(t: &Together) {
    let first = timeout(Duration::from_millis(100), t.engine.sync());
    first.await.expect_err("a second look");
}

#[tokio::test(start_paused = true)]
async fn an_undone_plan_waits_for_the_list() {
    let (t, undone) = undo_with(async |t| t.stop_the_lag()).await;

    assert_eq!(undone, Done(PUT_BACK.into()));
    let order = ["PAY-4", "PAY-5", "PAY-6", "PAY-7"];
    assert_eq!(t.shown(None), order);
    t.after(60).await;
    assert_eq!(t.shown(None), order);
}

/// They put another story behind it, too. On the board that one is beside ours
/// as well, but this isn't the place that the undo is for.
#[tokio::test(start_paused = true)]
async fn a_colleague_can_move_the_story_while_an_undo_waits() {
    let (t, undone) = undo_with(async |t| {
        t.stop_the_lag();
        read_once(t).await;
        t.colleague_puts(5, Some(4), None);
        t.colleague_puts(3, Some(4), None);
        t.engine.sync().await;
    })
    .await;

    let text = "Only partly undone. PAY-5 was in the backlog (at the end) and is now in the \
                backlog (before PAY-3). Someone else moved it. Done: PAY-5 to the backlog. \
                Not done: PAY-5 before PAY-6.";
    assert_eq!(undone, Failed(text.into()));
    let order = ["PAY-5", "PAY-3", "PAY-4", "PAY-6", "PAY-7"];
    assert_eq!(t.in_jira(None), order);
}

/// The first list knows that the story is back. The next one is older again,
/// from before the plan.
#[tokio::test(start_paused = true)]
async fn an_older_list_does_not_end_an_undo() {
    let (t, undone) = undo_with(async |t| {
        t.stop_the_lag();
        read_once(t).await;
        t.fake.edit(|data| {
            data.lagging = Some(backlog().issues);
            data.writes.lags = true;
        });
        sleep(Duration::from_secs(4)).await;
        t.stop_the_lag();
    })
    .await;

    assert_eq!(undone, Done(PUT_BACK.into()));
    assert_eq!(t.in_jira(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
}

/// A rank that never works keeps no other story out of its sprint.
#[tokio::test(start_paused = true)]
async fn an_undo_brings_every_story_back_to_its_list_first() {
    let t = Together::with(backlog()).await;
    let plan = Action::SetSprint {
        keys: vec![key(1), key(5)],
        sprint: Some(2),
    };
    assert!(matches!(t.act(plan).await, Done(_)));
    t.fake.edit(|data| data.writes.lags = true);

    let undone = t.act(t.latest_undo()).await;

    assert!(t.in_jira(Some(1)).contains(&"PAY-1".into()));
    assert!(t.in_jira(None).contains(&"PAY-5".into()));
    let text = "Only partly undone. Jira's lists don't agree about PAY-5 yet. Try again in a \
                moment. Done: PAY-5 to the backlog; PAY-1 to Sprint 1. \
                Not done: PAY-5 before PAY-6; PAY-1 before PAY-2.";
    assert_eq!(undone, Failed(text.into()));
}
