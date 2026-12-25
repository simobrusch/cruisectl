//! An undo takes an edit back, but only as long as the story still has it.

use super::*;
use crate::domain::{JiraAccount, StoryRequest};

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

fn other_account() -> JiraAccount {
    JiraAccount {
        site: "other.example".into(),
        email: "x@example.com".into(),
        board: 1,
    }
}

fn log_in_as(e: &Editor, account: Option<JiraAccount>) {
    e.t.engine
        .change(|state| state.change_account(account, false));
}

/// The new account can have another story with the same key.
#[tokio::test(start_paused = true)]
async fn an_edit_on_its_way_is_not_offered_in_another_account() {
    let e = editor().await;
    let mine = e.t.engine.lock().whose.account.clone();
    e.t.fake.on_edit(after(5));
    let page = e.titled("Mine").await;
    let (engine, me, request) = (e.t.engine.clone(), e.t.me, send(&page, false));
    let account = mine.clone();
    let saving = tokio::spawn(async move { engine.story(me, account, request).await });
    wait_ms(1).await;
    assert_eq!(offered(&e), Some(format!("the edit of {KEY}")));

    log_in_as(&e, Some(other_account()));
    assert_eq!(offered(&e), None);
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
    saving.await.expect("no panic");
    assert_eq!(e.jira(KEY).await.title, "Mine");
    assert_eq!(offered(&e), None);
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn an_unclear_edit_is_only_offered_in_its_own_account() {
    let e = editor().await;
    let mine = e.t.engine.lock().whose.account.clone();
    e.t.fake.on_edit(lost(1));
    e.t.fake.on_find(failing(PortError::Offline));
    let page = e.titled("Mine").await;
    e.send(&page).await;
    log_in_as(&e, Some(other_account()));
    assert_eq!(offered(&e), None);
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));

    log_in_as(&e, mine);
    assert_eq!(offered(&e), Some(format!("the edit of {KEY}")));
}

#[tokio::test(start_paused = true)]
async fn an_undo_on_its_way_hides_nothing_in_another_account() {
    let e = editor().await;
    let mine = e.t.engine.lock().whose.account.clone();
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(after(5));
    let undo = e.t.start(e.t.latest_undo()).await;
    log_in_as(&e, Some(other_account()));
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
    log_in_as(&e, mine);
    assert_eq!(e.t.undo().await, busy(KEY));
    undo.await.expect("no panic");
    assert_eq!(e.t.undo().await, failed(NOTHING_TO_UNDO));
}

/// Both accounts have an undo on its way, and the first one ends.
#[tokio::test(start_paused = true)]
async fn the_end_of_an_undo_does_not_hide_the_one_of_another_account() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    e.t.fake.on_edit(after(5));
    let first = e.t.start(e.t.latest_undo()).await;

    let other = Some(other_account());
    log_in_as(&e, other.clone());
    e.t.engine.sync().await;
    e.t.fake.on_edit(after(0));
    let ask = |request| e.t.engine.story(e.t.me, other.clone(), request);
    let StoryAnswer::Page(mut page) = ask(StoryRequest::Edit { key: key(KEY) }).await else {
        panic!("no form");
    };
    page.input.title = "Theirs".into();
    ask(send(&page, true)).await;
    e.t.fake.on_edit(after(60));
    let second = e.t.start(e.t.latest_undo()).await;
    first.await.expect("no panic");
    assert!(!second.is_finished());
    assert_eq!(e.t.undo().await, busy(KEY));
    second.await.expect("no panic");
}

/// Saves an edit of PAY-155 and two of [`KEY`], and takes the first and the last one
/// back at the same time, for so many seconds.
async fn two_undos(e: &Editor, seconds: (u64, u64)) -> [JoinHandle<ActionOutcome>; 2] {
    let save = async |name: &str, title: &str| {
        let mut page = e.open_key(name).await;
        page.input.title = title.into();
        assert!(matches!(e.send(&page).await, StoryAnswer::Done(_)));
    };
    save("PAY-155", "First").await;
    e.t.fake.on_edit(after(seconds.0));
    let first = e.t.start(e.t.latest_undo()).await;
    e.t.fake.on_edit(after(0));
    save(KEY, "Older").await;
    save(KEY, "Newer").await;
    e.t.fake.on_edit(after(seconds.1));
    let second = e.t.start(e.t.latest_undo()).await;
    e.t.fake.on_edit(after(0));
    [first, second]
}

#[tokio::test(start_paused = true)]
async fn the_end_of_an_undo_does_not_hide_a_later_one() {
    let e = editor().await;
    let [first, second] = two_undos(&e, (5, 60)).await;
    first.await.expect("no panic");
    assert!(!second.is_finished());
    assert_eq!(offered(&e), None);
    assert_eq!(e.t.undo().await, busy(KEY));
    second.await.expect("no panic");
    assert_eq!(offered(&e), Some(format!("the edit of {KEY}")));
}

#[tokio::test(start_paused = true)]
async fn the_end_of_an_undo_does_not_hide_an_earlier_one() {
    let e = editor().await;
    let [first, second] = two_undos(&e, (60, 5)).await;
    second.await.expect("no panic");
    assert!(!first.is_finished());
    // The older edit came after the first undo.
    assert!(matches!(e.t.undo().await, Done(_)));
    assert_eq!(e.t.undo().await, busy("PAY-155"));
    first.await.expect("no panic");
}
