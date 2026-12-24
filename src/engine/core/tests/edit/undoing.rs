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

/// What the window says that `u` takes back.
fn offered(e: &Editor) -> Option<String> {
    e.t.offer().map(|offer| offer.what)
}

#[tokio::test(start_paused = true)]
async fn the_offer_is_about_the_latest_change_also_if_that_is_an_edit() {
    let e = editor().await;
    e.t.act(move_to("PAY-155", "In Progress")).await;
    let moved = Some("PAY-155 to In Progress".to_string());
    assert_eq!(offered(&e), moved);

    let page = e.titled("Mine").await;
    e.send(&page).await;
    let edited = Some(format!("the edit of {KEY}"));
    assert_eq!(offered(&e), edited);
    e.t.act(move_to("PAY-142", "Done")).await;
    assert_eq!(offered(&e).as_deref(), Some("PAY-142 to Done"));

    assert!(matches!(e.t.undo().await, Done(_)));
    assert_eq!(offered(&e), edited);
    assert!(matches!(e.t.undo().await, Done(_)));
    assert_ne!(e.jira(KEY).await.title, "Mine");
    assert_eq!(offered(&e), moved);
}

/// The user saw another offer, so nothing is taken back.
#[tokio::test(start_paused = true)]
async fn an_offer_that_is_no_longer_the_latest_takes_no_edit_back() {
    let e = editor().await;
    e.t.act(move_to("PAY-155", "In Progress")).await;
    let old = e.t.latest_undo();
    let page = e.titled("First").await;
    e.send(&page).await;
    let newer = format!("There is a newer change now: the edit of {KEY}. Nothing was undone.");
    assert_eq!(e.t.act(old).await, failed(&newer));
    assert_eq!(e.jira(KEY).await.title, "First");

    let mut page = e.open().await;
    page.input.title = "Second".into();
    e.send(&page).await;
    let twice = e.t.latest_undo();
    assert!(matches!(e.t.act(twice.clone()).await, Done(_)));
    let gone = "This change can't be undone any more. Nothing was undone.";
    assert_eq!(e.t.act(twice).await, failed(gone));
    assert_eq!(e.jira(KEY).await.title, "First");
}

/// Then `u` says why it can't be taken back, and never means an older change.
#[tokio::test(start_paused = true)]
async fn an_edit_that_is_unclear_hides_what_was_before_it() {
    let e = editor().await;
    e.t.act(move_to("PAY-155", "In Progress")).await;
    e.t.fake.on_edit(lost(1));
    e.t.fake.on_find(failing(PortError::Offline));
    let page = e.titled("Mine").await;
    e.send(&page).await;
    assert_eq!(offered(&e), Some(format!("the edit of {KEY}")));
    let outcome = e.t.undo().await;
    assert!(
        matches!(&outcome, Failed(why) if why.contains("unclear")),
        "{outcome:?}"
    );
    assert_eq!(e.t.column("PAY-155"), "In Progress");
}

/// What moves nothing can't be undone, so it doesn't stand before an edit either.
#[tokio::test(start_paused = true)]
async fn a_move_to_the_same_place_hides_no_edit() {
    let e = editor().await;
    e.t.act(move_to("PAY-155", "In Progress")).await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_change(after(5));
    let nothing = e.t.start(move_to("PAY-155", "In Progress")).await;
    assert_eq!(offered(&e), Some(format!("the edit of {KEY}")));
    assert!(matches!(e.t.undo().await, Done(_)));
    assert_ne!(e.jira(KEY).await.title, "Mine");
    nothing.await.expect("no panic");
}

#[tokio::test(start_paused = true)]
async fn nobody_is_offered_to_undo_an_undo_of_an_edit() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(after(5));
    let undo = e.t.start(e.t.latest_undo()).await;
    assert_eq!(offered(&e), None);
    assert!(matches!(undo.await.expect("no panic"), Done(_)));
}
