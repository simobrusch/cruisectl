//! Undos of which Jira refuses stories, or about which it has a question.

use super::fake::Reply;
use super::shape::refusing;
use super::*;
use crate::domain::FieldAnswer;
use crate::ports::StatusMove;

const TWO: [&str; 2] = ["PAY-160", "PAY-161"];

fn fixed() -> FieldAnswer {
    FieldAnswer {
        id: "resolution".into(),
        value: "1".into(),
    }
}

/// The demo asks for a resolution on the way to Done, so the way back there
/// needs an answer.
async fn move_out_of_done(t: &Setup) {
    let answer = fixed();
    for (to, fields) in [("Done", vec![answer]), ("To Do", Vec::new())] {
        let action = Action::MoveStory {
            key: key("PAY-148"),
            to: status(to).id,
            via: None,
            fields,
        };
        assert!(matches!(t.act(action).await, Done(_)));
    }
}

/// The refused story marked the old place of the one before it.
#[tokio::test(start_paused = true)]
async fn an_undo_goes_on_without_the_refused_stories() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(refusing(&["PAY-157"]));

    let outcome = t.undo().await;

    let text = "PAY-157: It is locked. Undone: moved PAY-155 to Sprint 42.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.fake.changes()[2..], ["rank PAY-155: PAY-158"]);
    assert_eq!(t.ranked(Some(42))[..2], ["PAY-155", "PAY-158"]);
    t.assert_order_as_in_jira("after the undo").await;
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_is_refused_as_a_whole_can_be_tried_again() {
    let t = synced_engine().await;
    t.act(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(refusing(&TWO));

    assert_eq!(t.undo().await, failed("PAY-160, PAY-161: It is locked."));

    t.fake.on_change(Reply::default());
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.ranked(None), TWO);
}

/// It was asked for both stories, but only one of them has to go back.
#[tokio::test(start_paused = true)]
async fn an_undo_that_waits_takes_back_what_was_not_refused() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..refusing(&["PAY-161"])
    });
    let both = t.start(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(Reply::default());
    let undo = t.start(Action::Undo).await;

    both.await.expect("act");

    let undone = undo.await.expect("act");
    assert_eq!(undone, done("Undone: moved PAY-160 to the backlog."));
    assert_eq!(t.ranked(None), TWO);
    t.assert_order_as_in_jira("after the undo").await;
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_needs_an_answer_is_dropped_and_says_what_to_do() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    move_out_of_done(&t).await;

    let text = "Jira needs more for this: Resolution. An undo can't ask you for that, \
        so move PAY-148 to Done in Jira. Nothing was changed.";
    assert_eq!(t.undo().await, failed(text));
    assert_eq!(t.now().log[0].result, text);
    assert_eq!(t.status("PAY-148"), "To Do");

    // The older ones have their turn. The next one would need that move first.
    let text = "PAY-148 is now in To Do, so this can't be undone.";
    assert_eq!(t.undo().await, failed(text));
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.ranked(None), TWO);
}

/// The older undo was fine all along: it only needs that move first.
#[tokio::test(start_paused = true)]
async fn an_older_undo_works_after_the_move_in_jira() {
    let t = synced_engine().await;
    move_out_of_done(&t).await;
    assert!(matches!(t.undo().await, Failed(_)));

    let in_jira = StatusMove {
        id: issue("PAY-148"),
        key: key("PAY-148"),
        expected: status("To Do").id,
        to: vec![status("Done").id],
        via: None,
        fields: vec![fixed()],
    };
    let moved = t.fake.world.jira.move_story(&in_jira).await;
    assert!(moved.is_ok(), "{moved:?}");
    let undone = t.undo().await;

    assert_eq!(undone, done("Undone: moved PAY-148 to In Progress."));
}
