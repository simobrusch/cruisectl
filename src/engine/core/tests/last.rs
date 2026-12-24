//! Places that depend on what else is on its way: the end of a list, and the
//! neighbors that tell Jira where a story should still be.

use super::fake::{Reply, after};
use super::*;

/// Runs two actions at once. Jira makes each one after its own delay.
async fn both(t: &Setup, first: (Action, u64), second: (Action, u64)) {
    let mut tasks = Vec::new();
    for (action, wait) in [first, second] {
        t.fake.on_change(Reply {
            wait: Duration::from_secs(wait),
            ..after(1)
        });
        tasks.push(t.start(action).await);
    }
    let shown = LISTS.map(|list| t.ranked(list));
    for task in tasks {
        let outcome = task.await.expect("act");
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    assert_eq!(LISTS.map(|list| t.ranked(list)), shown, "as shown at once");
    t.engine.sync().await;
    assert_eq!(LISTS.map(|list| t.ranked(list)), shown, "as in Jira");
    assert!(t.fake.misplaced().is_empty(), "{:?}", t.fake.misplaced());
}

#[tokio::test(start_paused = true)]
async fn a_rank_to_the_end_and_a_sprint_change_of_the_list_wait_for_each_other() {
    let last = synced_engine().await.ranked(Some(42)).pop().expect("last");
    let leaves = || set_sprint(&[&last], None);
    let comes = || set_sprint(&["PAY-160"], Some(42));
    let to_end = || rank("PAY-151", None);
    for (first, second) in [
        (leaves(), to_end()),
        (comes(), to_end()),
        (to_end(), leaves()),
        (to_end(), comes()),
    ] {
        for waits in [(1, 5), (5, 1)] {
            let t = synced_engine().await;
            both(&t, (first.clone(), waits.0), (second.clone(), waits.1)).await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_rank_to_the_end_and_other_ranks_of_the_list_wait_for_each_other() {
    let last = synced_engine().await.ranked(Some(42)).pop().expect("last");
    let away = || rank(&last, Some("PAY-142"));
    let to_end = || rank("PAY-151", None);
    let other_to_end = || rank("PAY-155", None);
    for (first, second) in [
        (away(), to_end()),
        (to_end(), away()),
        (to_end(), other_to_end()),
    ] {
        for waits in [(1, 5), (5, 1)] {
            let t = synced_engine().await;
            both(&t, (first.clone(), waits.0), (second.clone(), waits.1)).await;
        }
    }
}

/// The other lists have another end.
#[tokio::test(start_paused = true)]
async fn a_rank_to_the_end_does_not_wait_for_other_lists() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let sprint = t.start(set_sprint(&["PAY-160"], Some(43))).await;
    let status = t.start(move_to("PAY-155", "In Progress")).await;

    let rank = t.start(rank("PAY-151", None)).await;

    assert_eq!(t.fake.changes().len(), 3);
    for task in [sprint, status, rank] {
        assert!(matches!(task.await.expect("act"), Done(_)));
    }
}

/// An undo starts at once, unless it goes to the end of such a list.
#[tokio::test(start_paused = true)]
async fn an_undo_to_the_end_waits_for_a_sprint_change_of_the_list() {
    let t = synced_engine().await;
    let last = t.ranked(Some(42)).pop().expect("last");
    t.act(rank(&last, Some("PAY-142"))).await;
    t.fake.on_change(after(5));
    let other = Uuid::new_v4();
    let engine = t.engine.clone();
    let action = set_sprint(&["PAY-160"], Some(42));
    let comes = tokio::spawn(async move { engine.act(other, 0, action, true).await });
    wait_ms(1).await;

    let undo = t.start(t.latest_undo()).await;

    assert_eq!(t.fake.changes().len(), 2, "it waits");
    assert_eq!(
        t.ranked(Some(42)).pop().as_ref(),
        Some(&last),
        "but is shown"
    );
    comes.await.expect("act");
    let undone = undo.await.expect("act");
    assert_eq!(undone, done(&format!("Undone: moved {last} to the end.")));
    t.assert_order_as_in_jira("after the undo").await;
    assert!(t.fake.misplaced().is_empty());
}

/// Together they would take both neighbors from the third one, which Jira then
/// takes for a change of someone else.
#[tokio::test(start_paused = true)]
async fn a_rank_waits_until_one_of_its_neighbors_stays() {
    let t = synced_engine().await;
    let order = t.ranked(Some(42));
    let [first, ours, next] = [&order[0], &order[1], &order[2]];
    t.fake.on_change(after(5));
    let a = t.start(set_sprint(&[first], Some(43))).await;
    let b = t.start(set_sprint(&[next], Some(43))).await;

    let rank = t.start(rank(ours, Some(&order[5]))).await;

    for task in [a, b, rank] {
        let outcome = task.await.expect("act");
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    t.assert_order_as_in_jira("at the end").await;
}

/// The rank is on its way, and then its neighbors go.
#[tokio::test(start_paused = true)]
async fn the_last_neighbor_of_a_rank_waits_for_it() {
    let t = synced_engine().await;
    let order = t.ranked(Some(42));
    t.fake.on_change(Reply {
        wait: Duration::from_secs(5),
        ..Reply::default()
    });
    let rank = t.start(rank(&order[1], Some(&order[5]))).await;
    t.fake.on_change(Reply::default());

    let away = t.start(set_sprint(&[&order[0], &order[2]], Some(43))).await;

    for task in [rank, away] {
        let outcome = task.await.expect("act");
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    t.assert_order_as_in_jira("at the end").await;
}

/// The one that Jira makes last ends up nearest to the place.
#[tokio::test(start_paused = true)]
async fn changes_to_the_same_place_wait_for_each_other() {
    let next = "PAY-157";
    for (first, second) in [
        (rank("PAY-158", Some(next)), rank("PAY-142", Some(next))),
        (
            set_sprint(&["PAY-160"], Some(43)),
            set_sprint(&["PAY-161"], Some(43)),
        ),
    ] {
        for waits in [(1, 5), (5, 1)] {
            let t = synced_engine().await;
            both(&t, (first.clone(), waits.0), (second.clone(), waits.1)).await;
        }
    }
}

/// The first neighbor is already gone when the second one wants to go. The rank
/// has told Jira about both.
#[tokio::test(start_paused = true)]
async fn a_neighbor_that_is_gone_does_not_count_for_a_rank_on_its_way() {
    let t = synced_engine().await;
    let order = t.ranked(Some(42));
    t.fake.on_change(Reply {
        wait: Duration::from_secs(5),
        ..Reply::default()
    });
    let rank_ours = t.start(rank(&order[3], Some(&order[6]))).await;
    t.fake.on_change(Reply::default());
    let before = t.act(rank(&order[2], Some(&order[0]))).await;
    assert!(matches!(before, Done(_)), "{before:?}");

    let next = t.start(rank(&order[4], Some(&order[9]))).await;

    for task in [rank_ours, next] {
        let outcome = task.await.expect("act");
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    t.assert_order_as_in_jira("at the end").await;
}

/// Later ranks to the end would take both neighbors away from the story.
#[tokio::test(start_paused = true)]
async fn a_waiting_undo_goes_before_other_ranks_of_the_list() {
    let t = synced_engine().await;
    let order = t.ranked(Some(42));
    let last = order.last().expect("last");
    t.fake.on_change(after(5));
    let mut tasks = vec![t.start(rank(&order[1], None)).await];
    for name in [&order[3], last] {
        tasks.push(t.start(rank(name, None)).await);
    }
    t.start(move_to(&order[1], "Done")).await;

    tasks.push(t.start(t.latest_undo()).await);

    for task in tasks {
        let outcome = task.await.expect("act");
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
    assert_eq!(t.ranked(Some(42))[1], order[1]);
    t.assert_order_as_in_jira("at the end").await;
}

/// A colleague moved both neighbors of a slow rank. Our other changes can't
/// make that worse.
#[tokio::test(start_paused = true)]
async fn a_rank_that_lost_its_place_holds_up_nothing_else() {
    for action in [
        move_to("PAY-163", "Done"),
        rank("PAY-164", Some("PAY-163")),
        set_sprint(&["PAY-163"], None),
    ] {
        let t = synced_engine().await;
        let order = t.ranked(Some(42));
        t.fake.on_change(Reply {
            wait: Duration::from_secs(18),
            ..Reply::default()
        });
        t.start(rank(&order[3], Some(&order[6]))).await;
        for neighbor in [&order[2], &order[4]] {
            t.elsewhere(set_sprint(&[neighbor], None)).await;
        }
        t.engine.sync().await;

        t.start(action.clone()).await;

        assert_eq!(t.fake.changes().len(), 2, "{action:?} waits");
    }
}

/// Of two clients, since an undo takes back what waits for its own one.
#[tokio::test(start_paused = true)]
async fn waiting_undos_are_shown_in_the_order_in_which_they_go() {
    let t = synced_engine().await;
    let last = t.ranked(Some(42)).pop().expect("last");
    t.act(rank(&last, Some("PAY-142"))).await;
    t.fake.on_change(after(5));
    let mut tasks = Vec::new();
    for action in [set_sprint(&["PAY-160"], Some(42)), rank("PAY-151", None)] {
        let engine = t.engine.clone();
        let act = async move { engine.act(Uuid::from_u128(1), 0, action, true).await };
        tasks.push(tokio::spawn(act));
        wait_ms(1).await;
    }

    tasks.push(t.start(t.latest_undo()).await);

    let shown = t.ranked(Some(42));
    for task in tasks {
        assert!(matches!(task.await.expect("act"), Done(_)));
    }
    t.assert_order_as_in_jira("at the end").await;
    assert_eq!(shown, t.ranked(Some(42)), "as shown at once");
}
