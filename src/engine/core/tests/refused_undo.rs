//! Undos of which Jira refuses stories, or about which it has a question.

use super::fake::{Reply, after, failing};
use super::shape::refusing;
use super::*;
use crate::domain::{Choice, FieldAnswer, FieldAsk};
use crate::engine::call::Call;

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
    let undo = t.start(t.latest_undo()).await;

    both.await.expect("act");

    let undone = undo.await.expect("act");
    assert_eq!(undone, done("Undone: moved PAY-160 to the backlog."));
    assert_eq!(t.ranked(None), TWO);
    t.assert_order_as_in_jira("after the undo").await;
}

/// What the demo asks for on the way to Done.
fn resolution() -> ActionOutcome {
    let option = |via: &str, label: &str| Choice {
        via: via.into(),
        label: label.into(),
    };
    ActionOutcome::NeedsFields(vec![FieldAsk {
        id: "resolution".into(),
        name: "Resolution".into(),
        options: vec![option("1", "Fixed"), option("2", "Cannot reproduce")],
    }])
}

fn answered(via: Option<&str>, fields: Vec<FieldAnswer>) -> Action {
    Action::Undo {
        change: 0,
        via: via.map(Into::into),
        fields,
    }
}

async fn ask(t: &Setup, request: u64, action: Action, confirmed: bool) -> ActionOutcome {
    t.engine.act(t.me, request, action, confirmed).await
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_needs_a_field_can_be_answered() {
    let t = synced_engine().await;
    move_out_of_done(&t).await;

    let asked = ask(&t, 7, t.latest_undo(), false).await;

    assert_eq!(asked, resolution());
    assert_eq!(t.status("PAY-148"), "To Do");
    let logged = "Jira needs more for this: Resolution. Nothing was changed.";
    assert_eq!(t.now().log[0].result, logged);

    let undone = ask(&t, 7, answered(None, vec![fixed()]), true).await;

    assert_eq!(undone, done("Undone: moved PAY-148 to Done."));
    assert_eq!(t.status("PAY-148"), "Done");
    // Now the change before it has its turn.
    let next = "Undone: moved PAY-148 to In Progress.";
    assert_eq!(t.undo().await, done(next));
}

/// Something else changed while the user was thinking.
#[tokio::test(start_paused = true)]
async fn the_answers_are_for_the_undo_that_asked() {
    let t = synced_engine().await;
    move_out_of_done(&t).await;
    ask(&t, 7, t.latest_undo(), false).await;
    t.act(move_to("PAY-142", "Done")).await;

    let undone = ask(&t, 7, answered(None, vec![fixed()]), true).await;

    assert_eq!(undone, done("Undone: moved PAY-148 to Done."));
    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn an_undo_without_an_answer_can_be_tried_again() {
    let t = synced_engine().await;
    move_out_of_done(&t).await;

    assert_eq!(ask(&t, 7, t.latest_undo(), false).await, resolution());
    assert_eq!(ask(&t, 8, t.latest_undo(), false).await, resolution());
}

#[tokio::test(start_paused = true)]
async fn the_way_that_was_chosen_for_an_undo_reaches_jira() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    let options = vec![Choice {
        via: "51".into(),
        label: "Reopen".into(),
    }];
    t.fake
        .on_change(failing(PortError::Choose(options.clone())));
    let asked = ask(&t, 7, t.latest_undo(), false).await;
    let question = "Which way should PAY-142 go to In Progress?".into();
    assert_eq!(asked, ActionOutcome::Choose { question, options });
    t.fake.on_change(Reply::default());

    let undone = ask(&t, 7, answered(Some("51"), Vec::new()), true).await;

    assert_eq!(undone, done("Undone: moved PAY-142 to In Progress."));
    let sent = t.fake.sent();
    let Some(Call::Move(change)) = sent.last() else {
        panic!("{sent:?}")
    };
    assert_eq!(change.via.as_deref(), Some("51"));
}

/// The undo waits for another change of the story, and only then asks.
#[tokio::test(start_paused = true)]
async fn an_undo_that_had_to_wait_can_be_answered_too() {
    let t = synced_engine().await;
    let done_with = Action::MoveStory {
        key: key("PAY-148"),
        to: status("Done").id,
        via: None,
        fields: vec![fixed()],
    };
    t.act(done_with).await;
    t.fake.on_change(after(5));
    let first = t.start(move_to("PAY-148", "To Do")).await;
    let (engine, me) = (t.engine.clone(), t.me);
    let action = t.latest_undo();
    let undo = tokio::spawn(async move { engine.act(me, 7, action, false).await });
    wait_ms(1).await;
    first.await.expect("act");
    assert_eq!(undo.await.expect("act"), resolution());

    let undone = ask(&t, 7, answered(None, vec![fixed()]), true).await;

    assert_eq!(undone, done("Undone: moved PAY-148 to Done."));
}

/// They must not be used for the latest change instead.
#[tokio::test(start_paused = true)]
async fn answers_without_a_question_undo_nothing() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;

    let outcome = ask(&t, 7, answered(None, vec![fixed()]), true).await;

    assert_eq!(outcome, failed(NOTHING_TO_UNDO));
    assert_eq!(t.column("PAY-142"), "Done");
}
