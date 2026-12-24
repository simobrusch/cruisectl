//! Someone else changes a story while Jira still answers our change of it.

use super::fake::after;
use super::*;
use crate::engine::sync::Round;
use crate::ports::Ask;

/// When the sync with the newer data ends.
#[derive(Clone, Copy, Debug)]
enum Sync {
    BeforeOurAnswer,
    AfterOurAnswer,
}

/// Runs our action, then the sync that saw what `elsewhere` did after it.
async fn overtaken(t: &Setup, action: Action, elsewhere: Action, sync: Sync) {
    t.fake.on_change(after(5));
    let task = t.start(action).await;
    t.elsewhere(elsewhere).await;
    if matches!(sync, Sync::AfterOurAnswer) {
        t.fake.on_fetch(after(10));
    }
    let sync = t.start_sync().await;
    assert!(matches!(task.await.expect("act"), Done(_)));
    sync.await.expect("sync");
    // The engine may ask Jira once more on its own.
    wait_ms(11_000).await;
    t.fake.on_change(after(0));
}

#[tokio::test(start_paused = true)]
async fn a_newer_place_wins_over_our_sprint_or_rank() {
    let cases = [
        (
            set_sprint(&["PAY-160"], Some(43)),
            set_sprint(&["PAY-160"], Some(42)),
            "PAY-160 was in Sprint 43 and is now in Sprint 42. Someone else moved it.",
        ),
        // Only one of our two stories was moved on.
        (
            set_sprint(&["PAY-160", "PAY-161"], Some(43)),
            set_sprint(&["PAY-161"], Some(42)),
            "PAY-161 was in Sprint 43 and is now in Sprint 42. Someone else moved it.",
        ),
        (
            rank("PAY-151", Some("PAY-155")),
            rank("PAY-151", Some("PAY-129")),
            "PAY-151 was in Sprint 42 (before PAY-155) and is now in Sprint 42 (before PAY-129). \
             Someone else moved it.",
        ),
        (
            rank("PAY-151", Some("PAY-155")),
            set_sprint(&["PAY-151"], None),
            "PAY-151 was in Sprint 42 (before PAY-155) and is now in the backlog (at the end). \
             Someone else moved it.",
        ),
    ];
    for (ours, theirs, refusal) in cases {
        for sync in [Sync::BeforeOurAnswer, Sync::AfterOurAnswer] {
            let t = synced_engine().await;

            overtaken(&t, ours.clone(), theirs.clone(), sync).await;

            for list in LISTS {
                let jira = t.ranked_in_jira(list).await;
                assert_eq!(t.ranked(list), jira, "{ours:?} {sync:?}");
            }
            assert_eq!(t.undo().await, failed(refusal), "{sync:?}");
        }
    }
}

/// The sync still brings the place from between the two changes. A change of the
/// sprint would make Jira refuse ours, so the other one is a rank.
#[tokio::test(start_paused = true)]
async fn our_sprint_change_stays_after_an_unknown_one_before_it() {
    let t = synced_engine().await;
    t.elsewhere(rank("PAY-160", None)).await;
    t.fake.on_fetch(after(10));
    let sync = t.start_sync().await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;

    // Jira is asked once more, and this answer comes later.
    t.fake.on_fetch(after(10));
    wait_ms(11_000).await;

    assert!(!sync.is_finished());
    assert_eq!(t.ranked(Some(43)), ["PAY-163", "PAY-164", "PAY-160"]);
    sync.await.expect("sync");
    assert_eq!(t.ranked(Some(43)), ["PAY-163", "PAY-164", "PAY-160"]);
}

/// Each change gives the other story two new neighbors.
#[tokio::test(start_paused = true)]
async fn our_own_changes_do_not_count_as_newer() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(15));
    let old_data = t.start_sync().await;
    t.fake.on_change(after(5));
    let first = t.start(rank("PAY-155", Some("PAY-158"))).await;
    t.fake.on_change(after(9));
    let second = t.start(rank("PAY-157", None)).await;

    first.await.expect("act");
    second.await.expect("act");

    let jira = t.ranked_in_jira(Some(42)).await;
    assert_eq!(jira[..2], ["PAY-155", "PAY-158"]);
    assert_eq!(t.ranked(Some(42)), jira);
    old_data.await.expect("sync");
    assert_eq!(t.ranked(Some(42)), jira);
}

/// With several threads, a sync can begin right after the undo looked at Jira
/// between two steps, and land once the undo is finished.
#[tokio::test(start_paused = true)]
async fn an_older_sync_does_not_take_back_the_steps_after_it() {
    let t = synced_engine().await;
    let before = [t.ranked(None), t.ranked(Some(42))];
    t.act(set_sprint(&["PAY-161", "PAY-155"], Some(43))).await;
    let jira = &t.fake.world.jira;
    let state = || t.engine.lock();
    let undo = t.latest_undo();
    let id = state().begin(t.me, 0, undo, true).expect("begin");
    let mut old = None;
    let mut count = 0;
    while let Some(step) = t.engine.next_step(id) {
        let call = state().send_off(id, &step).expect("fits");
        let reply = call.send(&**jira).await.expect("send");
        assert!(state().took(id, reply));
        if old.is_none() {
            state().begin_fetch();
            old = Some(jira.fetch(&Ask::everything()).await);
        }
        state().step_done(id, false);
        count += 1;
    }
    assert_eq!(count, 3);
    assert!(matches!(state().finish(id, Round::default()), Done(_)));

    t.engine
        .change(|state| state.take_jira(old.expect("fetch")));

    assert_eq!([t.ranked(None), t.ranked(Some(42))], before);
    assert!(state().has_doubts());
}
