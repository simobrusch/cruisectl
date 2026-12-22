//! The order of a list while it changes. It starts as 155, 157, 158, 142, 151.

use super::fake::{Reply, after, reading_after};
use super::*;

const START: [&str; 5] = ["PAY-155", "PAY-157", "PAY-158", "PAY-142", "PAY-151"];

fn first(t: &Setup, count: usize) -> Vec<String> {
    t.ranked(Some(42))[..count].to_vec()
}

#[tokio::test(start_paused = true)]
async fn data_that_already_has_our_ranks_keeps_their_order() {
    let t = synced_engine().await;
    assert_eq!(first(&t, 5), START);
    t.fake.on_fetch(reading_after(10));
    let sync = t.start_sync().await;
    t.act(rank("PAY-158", Some("PAY-157"))).await;
    t.act(rank("PAY-142", Some("PAY-157"))).await;

    sync.await.expect("sync");

    let order = ["PAY-155", "PAY-158", "PAY-142", "PAY-157"];
    assert_eq!(first(&t, 4), order);
    t.assert_order_as_in_jira("after the sync").await;
    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let saved = again.subscribe().borrow().stories.clone();
    assert_eq!(ranked(saved, Some(42)), t.ranked(Some(42)));
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_does_not_undo_a_colleagues_rank() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-158", Some("PAY-157"))).await;
    t.elsewhere(rank("PAY-142", Some("PAY-157"))).await;
    t.engine.sync().await;

    task.await.expect("act");

    let shown = t.ranked(Some(42));
    let at = |name: &str| shown.iter().position(|key| key == name);
    assert!(at("PAY-158") < at("PAY-157"), "{shown:?}");
    wait_ms(1).await;
    let order = ["PAY-155", "PAY-158", "PAY-142", "PAY-157"];
    assert_eq!(first(&t, 4), order);
    t.assert_order_as_in_jira("after the check").await;
    // At the start, during the change, and the check after it.
    assert_eq!(t.fetches(), 3);
}

#[tokio::test(start_paused = true)]
async fn the_neighbour_of_a_pending_rank_is_busy() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-158", Some("PAY-157"))).await;

    let neighbour = t.act(set_sprint(&["PAY-157"], None)).await;
    let first = t.act(set_sprint(&["PAY-157", "PAY-151"], None)).await;
    let last = t.act(set_sprint(&["PAY-151", "PAY-157"], None)).await;
    // Another story can go to the same place.
    let same_place = t.start(rank("PAY-142", Some("PAY-157"))).await;

    let busy = "PAY-157 is still being changed. Try again in a moment.";
    for outcome in [neighbour, first, last] {
        assert_eq!(outcome, failed(busy));
    }
    task.await.expect("act");
    assert_eq!(
        same_place.await.expect("act"),
        done("Moved PAY-142 before PAY-157.")
    );
}

/// The board shows both in Sprint 43, so "in another list" would confuse.
#[tokio::test(start_paused = true)]
async fn a_story_on_its_way_to_the_list_is_busy() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(set_sprint(&["PAY-160"], Some(43))).await;

    let neighbour = t.act(rank("PAY-163", Some("PAY-160"))).await;
    let moving = t.start(rank("PAY-160", Some("PAY-163"))).await;

    let busy = "PAY-160 is still being changed. Try again in a moment.";
    assert_eq!(neighbour, failed(busy));
    task.await.expect("act");
    let moved = moving.await.expect("act");
    assert_eq!(moved, done("Moved PAY-160 before PAY-163."));
}

#[tokio::test(start_paused = true)]
async fn a_rank_stays_when_someone_else_takes_its_neighbour_away() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-151", Some("PAY-157"))).await;
    t.elsewhere(set_sprint(&["PAY-157"], None)).await;
    t.engine.sync().await;
    let order = ["PAY-155", "PAY-151", "PAY-158", "PAY-142"];
    assert_eq!(first(&t, 4), order);
    t.fake.on_fetch(after(10));

    task.await.expect("act");

    // The check still runs.
    assert_eq!(first(&t, 4), order);
    wait_ms(11_000).await;
    t.assert_order_as_in_jira("after the check").await;
}

#[tokio::test(start_paused = true)]
async fn a_rank_does_not_follow_a_story_into_another_list() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-158", None)).await;
    t.elsewhere(set_sprint(&["PAY-158"], None)).await;
    t.elsewhere(rank("PAY-158", Some("PAY-160"))).await;

    t.engine.sync().await;

    t.assert_order_as_in_jira("while pending").await;
    t.fake.on_fetch(after(10));
    task.await.expect("act");
    t.assert_order_as_in_jira("after the answer").await;
}

/// Both answers come in the other order than Jira made the changes.
#[tokio::test(start_paused = true)]
async fn two_changes_of_an_order_at_once_are_checked() {
    let cases = [
        (
            rank("PAY-158", Some("PAY-157")),
            rank("PAY-142", Some("PAY-157")),
        ),
        (
            set_sprint(&["PAY-160"], Some(43)),
            set_sprint(&["PAY-161"], Some(43)),
        ),
    ];
    for (first, second) in cases {
        let t = synced_engine().await;
        t.fake.on_change(after(9));
        let slow = t.start(first).await;
        t.fake.on_change(after(5));
        let fast = t.start(second).await;

        fast.await.expect("act");
        slow.await.expect("act");
        wait_ms(1).await;

        t.assert_order_as_in_jira("after the check").await;
        assert_eq!(t.fetches(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_story_shows_in_its_place_while_a_rank_waits() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-151", Some("PAY-158"))).await;
    t.elsewhere(set_sprint(&["PAY-163"], Some(42))).await;
    t.elsewhere(rank("PAY-163", Some("PAY-157"))).await;

    t.engine.sync().await;

    assert_eq!(t.pending(), ["PAY-151"]);
    t.assert_order_as_in_jira("while pending").await;
    task.await.expect("act");
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_rank_that_jira_made_is_found() {
    let t = synced_engine().await;
    t.fake.on_change(after(60));

    let outcome = t.act(rank("PAY-158", Some("PAY-157"))).await;

    assert_eq!(outcome, done("Moved PAY-158 before PAY-157."));
    t.assert_order_as_in_jira("after the check").await;
    assert_eq!(t.fetches(), 2);
}

/// The check cannot tell while another rank of the same list is on its way.
#[tokio::test(start_paused = true)]
async fn an_unanswered_rank_stays_unclear_while_the_order_is_in_doubt() {
    let t = synced_engine().await;
    t.fake.on_change(after(60));
    let lost = t.start(rank("PAY-158", Some("PAY-157"))).await;
    wait_ms(15_000).await;
    t.fake.on_change(after(10));
    let other = t.start(rank("PAY-142", Some("PAY-155"))).await;

    let text = "PAY-158: Jira didn't answer, so it's unclear whether this worked. Sync to check.";
    assert_eq!(lost.await.expect("act"), failed(text));

    other.await.expect("act");
    wait_ms(1).await;
    t.assert_order_as_in_jira("after the check").await;
}

#[tokio::test(start_paused = true)]
async fn steady_ranking_asks_at_most_once_more_per_sync() {
    let t = synced_engine().await;
    t.fake.on_fetch(Reply {
        wait: Duration::from_millis(300),
        delay: Duration::from_millis(300),
        ..Reply::default()
    });
    t.fake.on_change(Reply {
        wait: Duration::from_millis(100),
        delay: Duration::from_millis(100),
        ..Reply::default()
    });
    let mut syncs = Vec::new();
    for round in 0..60 {
        if round % 10 == 0 {
            syncs.push(t.start_sync().await);
        }
        let name = START[1 + round % 4];
        let before = if round % 2 == 0 {
            Some("PAY-155")
        } else {
            None
        };
        assert!(matches!(t.act(rank(name, before)).await, Done(_)));
    }
    for sync in syncs {
        sync.await.expect("sync");
    }
    wait_ms(5_000).await;

    t.assert_order_as_in_jira("at rest").await;
    let fetches = t.fetches();
    assert!((8..=13).contains(&fetches), "{fetches}");
    wait_ms(60_000).await;
    assert_eq!(t.fetches(), fetches);
}
