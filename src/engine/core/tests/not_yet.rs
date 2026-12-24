//! An undo of a plan has a second half, the old place in the list. Jira's lists
//! may not know the first half yet.

use super::fake::{Reply, after, failing};
use super::*;

const WHY: &str = "Jira's lists don't agree about PAY-155 yet. Try again in a moment.";

fn not_yet() -> Reply {
    failing(PortError::NotYet(WHY.into()))
}

/// The story is back in its sprint, but its place there has to wait.
async fn half_done() -> (Setup, JoinHandle<ActionOutcome>) {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    t.fake.on_change(not_yet());
    wait_ms(6_000).await;
    (t, task)
}

fn ranks(t: &Setup) -> usize {
    let calls = t.fake.changes().into_iter();
    calls.filter(|call| call.starts_with("rank")).count()
}

#[tokio::test(start_paused = true)]
async fn an_undo_goes_on_once_the_lists_agree() {
    let (t, task) = half_done().await;
    let now = t.now();
    assert_eq!(now.putting_back, [key("PAY-155")]);
    assert_eq!(now.pending, [key("PAY-155")]);
    assert_eq!(ranks(&t), 1);
    wait_ms(2_000).await;
    t.fake.on_change(Reply::default());

    let outcome = task.await.expect("act");

    assert_eq!(outcome, done("Undone: moved PAY-155 to Sprint 42."));
    assert!(ranks(&t) > 1);
    assert_eq!(t.now().putting_back, []);
    t.assert_order_as_in_jira("put back").await;
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn after_ten_seconds_an_undo_stays_half_done() {
    let start = Instant::now();
    let (t, task) = half_done().await;

    let outcome = task.await.expect("act");

    let text = format!(
        "Only partly undone. {WHY} Done: PAY-155 to Sprint 42. \
         Not done: PAY-155 before PAY-157."
    );
    assert_eq!(outcome, failed(&text));
    // The first half took five seconds.
    let limits = Duration::from_secs(14)..=Duration::from_secs(16);
    let waited = start.elapsed();
    assert!(limits.contains(&waited), "{waited:?}");
    assert_eq!(t.now().putting_back, []);
    assert_eq!(t.now().log[0].result, text);
}

/// Every call has its own time, and the pause between them is short.
#[tokio::test(start_paused = true)]
async fn a_slow_call_is_not_cut_off_by_the_ten_seconds() {
    let (t, task) = half_done().await;
    t.fake.on_change(after(15));

    let outcome = task.await.expect("act");

    assert_eq!(outcome, done("Undone: moved PAY-155 to Sprint 42."));
    t.assert_order_as_in_jira("put back").await;
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_stops_meanwhile_logs_what_is_done() {
    let (t, task) = half_done().await;

    t.engine.give_up_running();

    let text = "Only partly undone. Done: PAY-155 to Sprint 42. \
                Not done: PAY-155 before PAY-157.";
    assert_eq!(task.await.expect("act"), failed(text));
    t.engine.saved().await;
    let saved = open_store(&t.dir).recent_log(1).expect("read the log");
    assert_eq!(saved.items[0].result, text);
}

/// The next try may find the story in its place, but nobody makes it any more.
#[tokio::test(start_paused = true)]
async fn an_engine_that_stops_before_another_try_says_what_jira_answered() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    t.fake.on_change(after(1));
    let task = t.start(t.latest_undo()).await;
    t.elsewhere(set_sprint(&["PAY-155"], None)).await;
    t.fake.on_change(Reply::default());
    wait_ms(1_500).await;
    assert_eq!(t.now().putting_back, [key("PAY-155")]);

    t.engine.give_up_running();

    let text = "Only partly undone. PAY-155 was in Sprint 42 (at the end) and is now in the \
                backlog. Someone else moved it. Done: PAY-155 to Sprint 42. \
                Not done: PAY-155 before PAY-157.";
    assert_eq!(task.await.expect("act"), failed(text));
}

/// Then nothing is half done, and the user can decide.
#[tokio::test(start_paused = true)]
async fn a_change_of_its_own_does_not_wait() {
    let t = synced_engine().await;
    t.fake.on_change(not_yet());

    let outcome = t.act(rank("PAY-155", None)).await;

    assert_eq!(outcome, failed(WHY));
    assert_eq!(ranks(&t), 1);
}
