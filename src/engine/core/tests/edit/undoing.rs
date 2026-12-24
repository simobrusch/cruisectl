//! An undo takes an edit back, but only as long as the story still has it.

use super::*;

fn text_of(outcome: &ActionOutcome) -> &str {
    match outcome {
        Done(text) | Failed(text) | ActionOutcome::Busy(text) => text,
        other => panic!("a text, not {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn an_undo_puts_back_what_the_user_changed_and_nothing_else() {
    let e = editor().await;
    let mut page = e.titled("Refunds").await;
    let old = e.jira(KEY).await;
    page.input.text = "Another text".into();
    e.send(&page).await;
    e.elsewhere(|input| input.estimate = Some(13.0)).await;

    let undone = e.t.undo().await;
    assert_eq!(
        undone,
        crate::engine::core::tests::done("Undone: the last change of PAY-157.")
    );
    let now = e.jira(KEY).await;
    assert_eq!(
        (&now.title, &now.description),
        (&old.title, &old.description)
    );
    assert_eq!(now.points, Some(13.0));
    assert_eq!(e.t.story(KEY).title, old.title);
    let log = &e.t.now().log[0];
    assert!(log.what.starts_with("undo: edit. "), "{}", log.what);
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn an_undo_never_replaces_a_later_change_of_somebody_else() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.elsewhere(|input| input.title = "Theirs".into()).await;
    let outcome = e.t.undo().await;
    let text = "Not undone: somebody changed PAY-157 since. This has another value now: “Title”.";
    assert_eq!(outcome, failed(text));
    assert_eq!(e.jira(KEY).await.title, "Theirs");
}

#[tokio::test(start_paused = true)]
async fn the_newest_change_goes_first_whatever_it_is() {
    let e = editor().await;
    let column = e.t.column(KEY);
    let page = e.titled("Mine").await;
    e.send(&page).await;
    let to = if column == "To Do" {
        "In Progress"
    } else {
        "To Do"
    };
    e.t.act(move_to(KEY, to)).await;

    e.t.undo().await;
    assert_eq!(
        (e.t.column(KEY), e.jira(KEY).await.title),
        (column, "Mine".into())
    );
    e.t.undo().await;
    assert_ne!(e.jira(KEY).await.title, "Mine");
}

#[tokio::test(start_paused = true)]
async fn an_undo_waits_for_nothing_that_is_on_its_way() {
    let e = editor().await;
    e.t.fake.on_edit(after(5));
    let page = e.titled("Mine").await;
    let (engine, me, request) = (e.t.engine.clone(), e.t.me, send(&page, false));
    let sending = tokio::spawn(async move { engine.story(me, None, request).await });
    while e.count("edit") == 0 {
        wait_ms(10).await;
    }
    assert_eq!(e.t.undo().await, busy(KEY));
    sending.await.expect("no panic");
}

#[tokio::test(start_paused = true)]
async fn a_change_that_nobody_knows_the_old_value_of_says_so() {
    let e = editor().await;
    e.t.fake.on_edit(lost(1));
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(Reply::default());
    let outcome = e.t.undo().await;
    let text = text_of(&outcome);
    assert!(
        text.starts_with("Not undone: cruisectl doesn't know"),
        "{text}"
    );
    assert_eq!(e.jira(KEY).await.title, "Mine");
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_failed_can_be_tried_again() {
    for (reply, start) in [
        (failing(PortError::Offline), "Not undone. You're offline."),
        (
            lost(0),
            "Not undone: Jira's answer got lost, and the story still has",
        ),
    ] {
        let e = editor().await;
        let page = e.titled("Mine").await;
        e.send(&page).await;
        e.t.fake.on_edit(reply);
        let outcome = e.t.undo().await;
        assert!(text_of(&outcome).starts_with(start), "{outcome:?}");
        e.t.fake.on_edit(Reply::default());
        let outcome = e.t.undo().await;
        assert!(matches!(outcome, Done(_)), "{outcome:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_undo_with_a_lost_answer_looks_what_jira_has() {
    let e = editor().await;
    let old = e.jira(KEY).await.title;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(lost(1));
    let undone = "Undone: the last change of PAY-157.";
    assert_eq!(e.t.undo().await, crate::engine::core::tests::done(undone));
    assert_eq!(e.jira(KEY).await.title, old);
}
