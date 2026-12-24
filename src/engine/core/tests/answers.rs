//! Answers of the user that Jira never got.

use super::fake::{Reply, after, failing};
use super::questions::{REQUEST, ask, choosing, finish, last_via, undo_via};
use super::*;
use crate::engine::change::Progress;
use crate::engine::failure::Failure;

/// What the user typed before is not lost because of a moment's trouble.
#[tokio::test(start_paused = true)]
async fn an_answer_that_was_surely_not_sent_can_be_sent_again() {
    let until = "2026-01-05T09:30:00Z".parse().expect("a time");
    let errors = [
        (
            PortError::Busy { until },
            "The service is busy. Try again after 09:30 UTC. Nothing was changed.",
        ),
        (
            PortError::NotSent("Too slow.".into()),
            "Too slow. Nothing was changed.",
        ),
        (PortError::Offline, OFFLINE),
    ];
    for (error, why) in errors {
        for is_undo in [false, true] {
            let t = synced_engine().await;
            let (first, answer, end) = if is_undo {
                t.act(finish(None)).await;
                let end = "Undone: moved PAY-142 to In Progress.";
                (t.latest_undo(), undo_via("51"), end)
            } else {
                (finish(None), finish(Some("51")), "Moved PAY-142 to Done.")
            };
            choosing(&t, first, false).await;
            t.fake.on_change(failing(error.clone()));

            for _ in 0..2 {
                let outcome = ask(&t, answer.clone(), false).await;
                assert_eq!(outcome, ActionOutcome::Busy(why.into()), "{is_undo}");
            }

            t.fake.on_change(Reply::default());
            t.engine.sync().await;
            assert_eq!(ask(&t, answer, false).await, done(end));
            assert_eq!(last_via(&t).as_deref(), Some("51"));
        }
    }
}

/// The answer had to wait for another change of the story.
#[tokio::test(start_paused = true)]
async fn an_answer_that_waited_until_jira_was_gone_can_be_sent_again() {
    let t = synced_engine().await;
    choosing(&t, finish(None), false).await;
    t.fake.on_change(after(5));
    let first = t.start(rank("PAY-142", None)).await;
    let (engine, me) = (t.engine.clone(), t.me);
    let answer = finish(Some("51"));
    let second = tokio::spawn(async move { engine.act(me, REQUEST, answer, false).await });
    wait_ms(1).await;
    t.engine.change(|state| state.offline = true);
    t.engine.change(|state| {
        let first = state.changes[0].id;
        state.answered(first, Progress::Failed(Failure::Port(PortError::Offline)));
        state.changes.remove(0);
        state.start_waiting();
    });

    let second = second.await.expect("act");

    assert_eq!(second, ActionOutcome::Busy(OFFLINE.into()));
    first.await.expect("act");
    t.fake.on_change(Reply::default());
    t.engine.sync().await;
    let moved = ask(&t, finish(Some("51")), false).await;
    assert_eq!(moved, done("Moved PAY-142 to Done."));
}

/// Then sending it again could make the change twice.
#[tokio::test(start_paused = true)]
async fn an_answer_with_an_unclear_end_is_over() {
    let t = synced_engine().await;
    choosing(&t, finish(None), false).await;
    t.fake
        .on_change(failing(PortError::NoAnswer("It broke.".into())));

    let outcome = ask(&t, finish(Some("51")), false).await;

    assert!(matches!(outcome, Failed(_)), "{outcome:?}");
    t.engine.change(|state| assert!(state.questions.is_empty()));
}
