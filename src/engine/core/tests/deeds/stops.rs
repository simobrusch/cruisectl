//! Deeds while the engine stops or crashes.

use super::*;
use crate::domain::LogEntry;

#[tokio::test(start_paused = true)]
async fn after_a_crash_nobody_sends_it_again_without_asking() {
    let w = World::new().await;
    w.hands.take_seconds(10);
    let deed = comment(&w.pr().id);
    let me = w.login();
    let _running = w.begin(1, &deed).await;
    assert_eq!(w.hands.deeds().len(), 1);

    let next = w.next_engine();
    next.sync().await;

    let line = next.subscribe().borrow().log[0].clone();
    assert_eq!(line.result, LogEntry::UNKNOWN_ON_GITHUB);
    let ask = next
        .do_deed(w.t.me, 1, Some(&me), deed.clone().into(), &YES)
        .await;
    let NeedsConfirmation(question) = ask else {
        panic!("{ask:?}");
    };
    assert!(
        question.starts_with("Nobody knows whether this worked"),
        "{question}"
    );
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_what_waits_and_says_what_is_unclear() {
    let w = World::new().await;
    w.hands.take_seconds(10);
    let pr = w.pr();
    let first = w.begin(1, &comment(&pr.id)).await;
    let second = w.begin(2, &merge(&pr)).await;

    w.t.engine.give_up_running();

    let first = text(first.await.expect("no panic"));
    assert!(
        first.contains("it's unclear whether this worked"),
        "{first}"
    );
    let second = text(second.await.expect("no panic"));
    assert_eq!(second, "Nothing was changed. The engine is stopping.");
    assert_eq!(w.hands.deeds().len(), 1);
    assert_eq!(w.t.now().log.len(), 1);
    assert_eq!(w.last_line().result, first);
    let late = text(w.say(3, &comment(&pr.id), &YES).await);
    let expected = "This wasn't sent again. The engine is stopping. Nobody knows yet whether \
        the first try worked.";
    assert_eq!(late, expected);
}

#[tokio::test(start_paused = true)]
async fn what_waits_at_a_stop_is_dropped_and_the_rest_may_finish() {
    let w = World::new().await;
    w.hands.take_seconds(3);
    let pr = w.pr();
    let first = w.begin(1, &comment(&pr.id)).await;
    let second = w.begin(2, &merge(&pr)).await;

    w.t.engine.give_up_waiting();

    let second = text(second.await.expect("no panic"));
    assert_eq!(second, "Nothing was changed. The engine is stopping.");
    assert!(matches!(
        first.await.expect("no panic"),
        ActionOutcome::Made { .. }
    ));
    assert_eq!(w.hands.deeds().len(), 1);
}

/// A window that closes doesn't take the deed with it.
#[tokio::test(start_paused = true)]
async fn a_deed_goes_on_without_its_window() {
    let w = World::new().await;
    w.hands.take_seconds(3);
    let running = w.begin(1, &comment(&w.pr().id)).await;

    running.abort();
    w.t.engine.forget_client(w.t.me);
    wait_ms(4_000).await;

    assert_eq!(w.last_line().result, "ok");
}
