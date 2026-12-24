//! An undo with several calls, while others change the same lists.

use super::fake::{Reply, after, reading_after};
use super::*;

const BOTH_BACK: &str = "sprint PAY-155 PAY-157: Some(42)";

/// Moves the first two stories of Sprint 42 away. The undo needs three calls.
async fn two_moved_away() -> Setup {
    let t = synced_engine().await;
    let moved = t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    assert_eq!(moved, done("Moved 2 stories to Sprint 43."));
    t
}

fn sent(t: &Setup) -> Vec<String> {
    t.fake.changes()[1..].to_vec()
}

#[tokio::test(start_paused = true)]
async fn a_sync_before_the_first_step_does_not_change_the_next_ones() {
    let t = synced_engine().await;
    let before = t.ranked(Some(42));
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(reading_after(5));
    let task = t.start(t.latest_undo()).await;
    // Jira still has both stories in Sprint 43.
    t.engine.sync().await;
    assert_eq!(t.ranked(Some(42)), before);
    t.fake.on_change(Reply::default());

    let outcome = task.await.expect("act");

    assert_eq!(outcome, done("Undone: moved 2 stories to Sprint 42."));
    let calls = [BOTH_BACK, "rank PAY-157: PAY-158", "rank PAY-155: PAY-157"];
    assert_eq!(sent(&t), calls);
    assert_eq!(t.ranked_in_jira(Some(42)).await, before);
    wait_ms(1).await;
    assert_eq!(t.ranked(Some(42)), before);
}

#[tokio::test(start_paused = true)]
async fn an_undo_stops_when_someone_took_the_neighbor_away() {
    let t = two_moved_away().await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    t.elsewhere(set_sprint(&["PAY-158"], None)).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    let text = "Only partly undone. Someone else moved a story in the meantime. \
                Done: PAY-155, PAY-157 to Sprint 42. \
                Not done: PAY-157 before PAY-158; PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
    assert_eq!(sent(&t), [BOTH_BACK]);
    t.assert_order_as_in_jira("after the undo").await;
    assert!(t.pending().is_empty());
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn many_steps_are_told_in_short() {
    let t = synced_engine().await;
    let names = t.ranked(Some(42));
    let names: Vec<&str> = names[..8].iter().map(String::as_str).collect();
    t.act(set_sprint(&names, Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    t.elsewhere(set_sprint(&["PAY-129"], None)).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    let text = "Only partly undone. Someone else moved a story in the meantime. \
                Done: 8 stories to Sprint 42. Not done: the order of 8 stories.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn an_undo_stops_when_one_of_its_stories_was_taken_away() {
    let t = two_moved_away().await;
    let task = t.start_undo_with_slow_second_step().await;
    t.elsewhere(set_sprint(&["PAY-157"], None)).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    let text = "Only partly undone. Someone else moved a story in the meantime. \
                Done: PAY-155, PAY-157 to Sprint 42; PAY-157 before PAY-158. \
                Not done: PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
    assert_eq!(sent(&t), [BOTH_BACK, "rank PAY-157: PAY-158"]);
    t.assert_order_as_in_jira("after the undo").await;
}

/// Jira made the rank before the neighbor left, so nothing went wrong.
#[tokio::test(start_paused = true)]
async fn a_last_step_is_done_although_its_neighbor_left_later() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-151", Some("PAY-157"))).await;
    t.elsewhere(set_sprint(&["PAY-157"], None)).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    assert_eq!(outcome, done("Moved PAY-151 before PAY-157."));
    t.assert_order_as_in_jira("after the answer").await;
}

/// The neighbor left and came back elsewhere, so the rank is history.
#[tokio::test(start_paused = true)]
async fn a_finished_rank_is_not_repeated_on_newer_data() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-151", Some("PAY-157"))).await;
    t.elsewhere(set_sprint(&["PAY-157"], None)).await;
    t.engine.sync().await;
    t.elsewhere(set_sprint(&["PAY-157"], Some(42))).await;

    task.await.expect("act");

    t.assert_order_as_in_jira("after the answer").await;
}

#[tokio::test(start_paused = true)]
async fn an_undo_does_not_take_back_what_someone_else_moved() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-161", "PAY-155"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    t.elsewhere(set_sprint(&["PAY-155"], None)).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    let text = "Only partly undone. Someone else moved a story in the meantime. \
                Done: PAY-161 to the backlog. \
                Not done: PAY-155 to Sprint 42; PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
    assert_eq!(sent(&t), ["sprint PAY-161: None"]);
    t.assert_order_as_in_jira("after the undo").await;
}

/// The undo goes on after it had to look at Jira in between.
#[tokio::test(start_paused = true)]
async fn an_order_is_in_doubt_again_when_an_undo_goes_on() {
    let t = synced_engine().await;
    let three = ["PAY-155", "PAY-157", "PAY-158"];
    t.act(set_sprint(&three, Some(43))).await;
    let task = t.start_undo_with_slow_second_step().await;
    assert_eq!(sent(&t)[1], "rank PAY-158: PAY-142");
    t.elsewhere(set_sprint(&["PAY-142"], None)).await;
    t.engine.sync().await;
    wait_ms(5_100).await;
    assert_eq!(sent(&t)[2..], ["rank PAY-157: PAY-158"]);
    t.elsewhere(rank("PAY-151", Some("PAY-158"))).await;
    t.engine.sync().await;

    let outcome = task.await.expect("act");

    assert_eq!(outcome, done("Undone: moved 3 stories to Sprint 42."));
    wait_ms(1).await;
    t.assert_order_as_in_jira("after the undo").await;
}

impl Setup {
    async fn start_undo_with_slow_second_step(&self) -> JoinHandle<ActionOutcome> {
        self.fake.on_change(Reply {
            delay: Duration::from_millis(10),
            ..Reply::default()
        });
        let task = self.start(self.latest_undo()).await;
        self.fake.on_change(after(5));
        wait_ms(20).await;
        assert_eq!(sent(self).len(), 2);
        task
    }
}
