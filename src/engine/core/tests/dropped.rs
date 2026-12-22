//! Changes that waited and are not sent: after a failure, an undo or a stop.

use super::fake::{Reply, failing};
use super::waiting::{all, down, place, press, slow, slow_engine, told};
use super::*;
use crate::ports::PortError;

const NOT_SENT: &str =
    "PAY-155: the next change wasn't sent, because the one before it wasn't confirmed.";

#[tokio::test(start_paused = true)]
async fn a_refused_or_unclear_change_drops_what_waits_and_says_so_once() {
    let unclear = Reply {
        wait: Duration::from_secs(30),
        ..Reply::default()
    };
    let refused = Reply {
        error: Some(PortError::Refused("No.".into())),
        ..slow()
    };
    for (reply, why) in [
        (refused, "No."),
        (
            unclear,
            "PAY-155: Jira didn't answer, so it's unclear whether this worked. The board shows what Jira says now.",
        ),
    ] {
        let t = synced_engine().await;
        let start = place(&t, "PAY-155");
        t.fake.on_change(reply);
        let tasks = vec![
            press(&t, move_to("PAY-155", "In Progress")).await,
            press(&t, move_to("PAY-155", "In Review")).await,
            press(&t, down(&t, "PAY-155")).await,
        ];

        let outcomes = all(tasks).await;

        assert_eq!(told(&outcomes), [&failed(why), &failed(NOT_SENT)]);
        assert_eq!(t.fake.changes().len(), 1);
        assert_eq!(t.now().log.len(), 1);
        assert_eq!(t.column("PAY-155"), "To Do");
        assert_eq!(place(&t, "PAY-155"), start);
        assert!(t.pending().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn an_undo_drops_what_waits_and_takes_back_what_was_done() {
    let t = slow_engine().await;
    let before = t.ranked(Some(42));
    let mut tasks = Vec::new();
    for _ in 0..2 {
        tasks.push(press(&t, down(&t, "PAY-155")).await);
    }
    let jump = place(&t, "PAY-155");
    assert_eq!(jump, 2);

    let undo = t.start(Action::Undo).await;

    assert_eq!(t.ranked(Some(42)), before, "shown at once");
    let again = t.undo().await;
    assert_eq!(
        again,
        failed("PAY-155 is still being changed. Try again in a moment.")
    );
    tasks.push(undo);
    let outcomes = all(tasks).await;
    assert_eq!(outcomes[1], done(""));
    assert!(matches!(&outcomes[2], Done(text) if text.starts_with("Undone: moved PAY-155")));
    assert_eq!(t.fake.changes().len(), 2, "one change and its undo");
    assert_eq!(t.now().log.len(), 2);
    assert_eq!(t.ranked(Some(42)), before);
    t.assert_order_as_in_jira("at the end").await;
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn an_undo_only_drops_what_waits_behind_the_change_of_someone_else() {
    let t = slow_engine().await;
    let (engine, other) = (t.engine.clone(), Uuid::new_v4());
    let theirs = move_to("PAY-155", "In Progress");
    let theirs = tokio::spawn(async move { engine.act(other, 0, theirs, true).await });
    wait_ms(1).await;
    let mine = t.start(move_to("PAY-155", "In Review")).await;

    let undone = t.undo().await;

    let text = "The change of PAY-155 wasn't sent yet, so it was dropped.";
    assert_eq!(undone, done(text));
    let outcomes = all(vec![theirs, mine]).await;
    assert_eq!(told(&outcomes), [&done("Moved PAY-155 to In Progress.")]);
    assert_eq!(t.column("PAY-155"), "In Progress");
    assert_eq!(t.fake.changes().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_waits_works_after_its_client_left() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let undo = t.start(Action::Undo).await;
    t.engine.forget_client(t.me);

    all(vec![first, undo]).await;

    assert_eq!(t.column("PAY-155"), "To Do");
    assert!(t.engine.lock().undo.is_empty());
}

#[tokio::test(start_paused = true)]
async fn what_waits_is_sent_although_its_client_left() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;
    first.abort();
    second.abort();
    t.engine.forget_client(t.me);

    wait_ms(3_000).await;

    assert_eq!(t.column("PAY-155"), "In Review");
    assert!(t.engine.lock().undo.is_empty());
}

#[tokio::test(start_paused = true)]
async fn at_a_stop_what_waits_is_not_done() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;

    t.engine.give_up_running();

    let outcomes = all(vec![first, second]).await;
    assert_eq!(
        outcomes[1],
        failed("PAY-155: the last change wasn't sent to Jira.")
    );
    wait_ms(3_000).await;
    assert_eq!(t.fake.changes().len(), 1);
    assert_eq!(t.now().log.len(), 1);
    assert!(t.pending().is_empty());
}

/// Each depends on the one before it, although only the first one failed.
#[tokio::test(start_paused = true)]
async fn all_that_builds_on_a_failed_change_is_dropped() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        error: Some(PortError::Refused("No.".into())),
        ..slow()
    });
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let both = t.start(set_sprint(&["PAY-155", "PAY-158"], Some(43))).await;
    let last = t.start(rank("PAY-158", Some("PAY-163"))).await;

    all(vec![first, both, last]).await;

    assert_eq!(t.fake.changes().len(), 1);
    assert!(t.pending().is_empty());
    t.assert_order_as_in_jira("at the end").await;
}

/// Someone else takes the neighbor away while the rank waits.
#[tokio::test(start_paused = true)]
async fn a_waiting_rank_that_lost_its_neighbor_is_refused() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(rank("PAY-155", Some("PAY-142"))).await;
    t.elsewhere(set_sprint(&["PAY-142"], None)).await;
    t.engine.sync().await;

    let outcomes = all(vec![first, second]).await;

    assert_eq!(outcomes[1], failed("PAY-142 is in another list."));
    assert_eq!(t.fake.changes().len(), 1);
    t.assert_order_as_in_jira("at the end").await;
}

#[tokio::test(start_paused = true)]
async fn offline_drops_what_waits() {
    let t = synced_engine().await;
    let offline = Reply {
        delay: Duration::from_secs(1),
        ..failing(PortError::Offline)
    };
    t.fake.on_change(offline);
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(move_to("PAY-155", "In Review")).await;

    let outcomes = all(vec![first, second]).await;

    assert_eq!(outcomes, [failed(OFFLINE), failed(NOT_SENT)]);
    assert_eq!(t.fake.changes().len(), 1);
}

async fn one_and_two_after_it(t: &Setup) -> Vec<JoinHandle<ActionOutcome>> {
    vec![
        t.start(set_sprint(&["PAY-155", "PAY-158"], Some(43))).await,
        t.start(move_to("PAY-155", "Done")).await,
        t.start(move_to("PAY-158", "Done")).await,
    ]
}

/// Of different stories, so that the user knows which cards went back.
#[tokio::test(start_paused = true)]
async fn the_one_text_names_every_story_that_was_dropped() {
    let t = slow_engine().await;
    let tasks = one_and_two_after_it(&t).await;
    t.engine.give_up_running();
    let text = "PAY-155, PAY-158: the last changes weren't sent to Jira.";
    assert_eq!(all(tasks).await[1..], [failed(text), done("")]);

    let t = synced_engine().await;
    t.fake.on_change(Reply {
        error: Some(PortError::Refused("No.".into())),
        ..slow()
    });
    let tasks = one_and_two_after_it(&t).await;
    let text = "PAY-155, PAY-158: the next changes weren't sent, \
        because the one before them wasn't confirmed.";
    assert_eq!(all(tasks).await[1..], [failed(text), done("")]);
}

/// Nobody else is there to hear of it.
#[tokio::test(start_paused = true)]
async fn what_is_dropped_after_its_client_left_is_logged() {
    let refused = Reply {
        error: Some(PortError::Refused("No.".into())),
        ..slow()
    };
    let entry = |name: &str, result: &str| (Some(name.to_string()), result.to_string());

    let t = synced_engine().await;
    t.fake.on_change(refused);
    let tasks = one_and_two_after_it(&t).await;
    t.engine.forget_client(t.me);
    all(tasks).await;

    let text = |name| {
        format!("{name}: the next change wasn't sent, because the one before it wasn't confirmed.")
    };
    let log = t.now().log.clone();
    let log: Vec<_> = log
        .iter()
        .map(|entry| (entry.target.clone(), entry.result.clone()))
        .collect();
    let expected = ["PAY-158", "PAY-155"].map(|name| entry(name, &text(name)));
    assert_eq!(log[..2], expected);
    assert!(log[2].1.contains("No."), "{log:?}");
    assert_eq!(log.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn what_waits_at_a_stop_after_its_client_left_is_logged() {
    let t = slow_engine().await;
    let tasks = one_and_two_after_it(&t).await;
    t.engine.forget_client(t.me);

    t.engine.give_up_running();

    all(tasks).await;
    let log = t.now().log.clone();
    let not_sent = log
        .iter()
        .filter(|entry| entry.result.contains("wasn't sent to Jira."));
    let stories: Vec<_> = not_sent.map(|entry| entry.target.as_deref()).collect();
    assert_eq!(stories, [Some("PAY-158"), Some("PAY-155")]);
    assert_eq!(log.len(), 3);
}
