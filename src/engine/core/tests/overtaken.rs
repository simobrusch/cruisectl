//! Changes that waited while someone else, or another UI, was faster.

use super::fake::{Reply, after};
use super::waiting::{all, slow_engine, told};
use super::*;

/// The rank is on its way, and all that follows waits for it.
async fn ranking() -> (Setup, JoinHandle<ActionOutcome>) {
    let t = slow_engine().await;
    let running = t.start(rank("PAY-155", Some("PAY-142"))).await;
    (t, running)
}

fn theirs(was: &str, place: &str) -> ActionOutcome {
    failed(&format!(
        "PAY-155 was in {was} and is now in {place}. Someone else moved it."
    ))
}

#[tokio::test(start_paused = true)]
async fn a_waiting_move_does_not_overwrite_the_move_of_a_colleague() {
    let (t, first) = ranking().await;
    let second = t.start(move_to("PAY-155", "In Progress")).await;
    t.moved_elsewhere("PAY-155", "To Do", "Done").await;
    t.engine.sync().await;
    assert_eq!(t.column("PAY-155"), "In Progress", "still the wish");
    let builds_on = t.start(set_sprint(&["PAY-155"], Some(43))).await;

    let outcomes = all(vec![first, second, builds_on]).await;

    assert_eq!(outcomes[1], theirs("To Do", "Done"));
    assert!(matches!(&outcomes[2], Failed(text) if text.contains("wasn't sent")));
    assert_eq!(t.fake.changes().len(), 1);
    assert_eq!(t.column("PAY-155"), "Done");
}

/// The second press takes the place of the first one, not what it started from.
#[tokio::test(start_paused = true)]
async fn another_press_does_not_hide_the_move_of_a_colleague() {
    let (t, first) = ranking().await;
    let second = t.start(move_to("PAY-155", "In Progress")).await;
    t.moved_elsewhere("PAY-155", "To Do", "Done").await;
    t.engine.sync().await;
    let third = t.start(move_to("PAY-155", "In Review")).await;

    let outcomes = all(vec![first, second, third]).await;

    assert_eq!(outcomes[1..], [done(""), theirs("To Do", "Done")]);
    assert_eq!(t.fake.changes().len(), 1);
    assert_eq!(t.column("PAY-155"), "Done");
}

#[tokio::test(start_paused = true)]
async fn a_waiting_sprint_change_does_not_overwrite_that_of_a_colleague() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let names = ["PAY-158", "PAY-155"];
    let second = t.start(set_sprint(&names, Some(43))).await;
    t.elsewhere(set_sprint(&["PAY-155"], None)).await;
    t.engine.sync().await;
    let third = t.start(set_sprint(&names, Some(43))).await;

    let outcomes = all(vec![first, second, third]).await;

    assert_eq!(
        outcomes[1..],
        [done(""), theirs("Sprint 42", "the backlog")]
    );
    assert_eq!(t.fake.changes().len(), 1);
    t.assert_order_as_in_jira("at the end").await;
}

#[tokio::test(start_paused = true)]
async fn what_a_colleague_did_already_is_not_sent() {
    let running = rank("PAY-155", Some("PAY-142"));
    let to_review = move_to("PAY-155", "In Review");
    let to_43 = set_sprint(&["PAY-155"], Some(43));
    for (first, waiting) in [(running, to_review.clone()), (to_review, to_43)] {
        let t = slow_engine().await;
        let first = t.start(first).await;
        let second = t.start(waiting.clone()).await;
        match waiting {
            Action::MoveStory { .. } => t.moved_elsewhere("PAY-155", "To Do", "In Review").await,
            sprint => t.elsewhere(sprint).await,
        }
        t.engine.sync().await;

        let outcomes = all(vec![first, second]).await;

        assert_eq!(outcomes[1], done(""));
        assert_eq!(t.fake.changes().len(), 1);
        assert_eq!(t.now().log.len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_waiting_rank_does_not_follow_the_story_into_another_list() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let second = t.start(rank("PAY-155", None)).await;
    t.elsewhere(set_sprint(&["PAY-155"], Some(43))).await;
    t.elsewhere(rank("PAY-155", Some("PAY-163"))).await;
    t.engine.sync().await;

    let outcomes = all(vec![first, second]).await;

    assert_eq!(outcomes[1], theirs("Sprint 42", "Sprint 43"));
    assert_eq!(t.fake.changes().len(), 1);
    t.assert_order_as_in_jira("at the end").await;
}

/// The rank only makes sense in the sprint, so the last change stays behind it.
#[tokio::test(start_paused = true)]
async fn a_newer_wish_does_not_jump_the_queue() {
    let t = slow_engine().await;
    let tasks = vec![
        t.start(move_to("PAY-155", "In Progress")).await,
        t.start(set_sprint(&["PAY-155"], Some(43))).await,
        t.start(rank("PAY-155", Some("PAY-163"))).await,
        t.start(set_sprint(&["PAY-155"], None)).await,
    ];

    let outcomes = all(tasks).await;

    assert_eq!(told(&outcomes).len(), 4);
    assert_eq!(outcomes[3], done("Moved PAY-155 to the backlog."));
    assert_eq!(
        t.fake.changes()[1..],
        [
            "sprint PAY-155: Some(43)",
            "rank PAY-155: PAY-163",
            "sprint PAY-155: None",
        ]
    );
    t.assert_order_as_in_jira("at the end").await;
}

/// Both hear what became of their own change.
#[tokio::test(start_paused = true)]
async fn the_wish_of_another_ui_is_not_replaced() {
    let (t, first) = ranking().await;
    let mine = t.start(move_to("PAY-155", "In Progress")).await;
    let (engine, other) = (t.engine.clone(), Uuid::new_v4());
    let theirs = move_to("PAY-155", "In Review");
    let theirs = tokio::spawn(async move { engine.act(other, 1, theirs, true).await });

    let outcomes = all(vec![first, mine, theirs]).await;

    let texts = [
        done("Moved PAY-155 to In Progress."),
        done("Moved PAY-155 to In Review."),
    ];
    assert_eq!(outcomes[1..], texts);
    assert_eq!(t.fake.changes().len(), 3);
}

/// A sprint change is undone while it runs, which asks once it is done. Until
/// the user says yes, another story changes.
#[tokio::test(start_paused = true)]
async fn a_yes_undoes_the_change_that_the_question_was_about() {
    let t = synced_engine().await;
    let before = t.ranked(Some(42));
    t.fake.on_change(after(5));
    let first = t.start(set_sprint(&["PAY-155"], Some(43))).await;
    t.fake.on_change(Reply::default());
    let (engine, me) = (t.engine.clone(), t.me);
    let action = t.latest_undo();
    let undo = tokio::spawn(async move { engine.act(me, 7, action, false).await });
    wait_ms(1).await;
    let other = t.act(rank("PAY-158", None)).await;
    let outcomes = all(vec![first, undo]).await;
    assert!(matches!(outcomes[1], NeedsConfirmation(_)), "{outcomes:?}");
    assert_eq!(other, done("Moved PAY-158 to the end."));

    let undone = t.engine.act(t.me, 7, t.latest_undo(), true).await;

    assert_eq!(undone, done("Undone: moved PAY-155 to Sprint 42."));
    assert!(t.ranked(Some(42)).contains(&"PAY-155".to_string()));
    assert_eq!(t.ranked(Some(42)).last(), Some(&"PAY-158".to_string()));
    assert_eq!(before.len(), t.ranked(Some(42)).len());
}

#[tokio::test(start_paused = true)]
async fn a_yes_that_comes_too_late_undoes_nothing_else() {
    let t = synced_engine().await;
    t.act(rank("PAY-158", None)).await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    let asked = t.engine.act(t.me, 7, t.latest_undo(), false).await;
    assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
    t.undo().await;
    let sent = t.fake.changes().len();

    let late = t.engine.act(t.me, 7, t.latest_undo(), true).await;

    let text = "The change of PAY-155 can't be undone any more.";
    assert_eq!(late, failed(text));
    assert_eq!(t.fake.changes().len(), sent);
}

#[tokio::test(start_paused = true)]
async fn an_undo_names_all_that_it_drops() {
    let t = slow_engine().await;
    let (engine, other) = (t.engine.clone(), Uuid::new_v4());
    let theirs = rank("PAY-155", None);
    let running = tokio::spawn(async move { engine.act(other, 1, theirs, true).await });
    wait_ms(1).await;
    let both = t.start(set_sprint(&["PAY-155", "PAY-158"], Some(43))).await;
    let one = t.start(move_to("PAY-158", "In Review")).await;

    let undone = t.undo().await;

    let text = "The changes of PAY-155, PAY-158 weren't sent yet, so they were dropped.";
    assert_eq!(undone, done(text));
    assert_eq!(t.pending(), ["PAY-155"]);
    let outcomes = all(vec![running, both, one]).await;
    assert_eq!(told(&outcomes).len(), 1);
    assert_eq!(t.fake.changes().len(), 1);
}

/// The undo itself only names the story of the change on its way.
#[tokio::test(start_paused = true)]
async fn what_an_undo_drops_besides_is_told_too() {
    let t = slow_engine().await;
    let first = t.start(move_to("PAY-155", "In Progress")).await;
    let both = t.start(set_sprint(&["PAY-155", "PAY-158"], Some(43))).await;

    let undo = t.start(t.latest_undo()).await;

    let outcomes = all(vec![first, both, undo]).await;
    let text = "The changes of PAY-155, PAY-158 weren't sent yet, so they were dropped.";
    assert_eq!(outcomes[1], done(text));
    assert_eq!(outcomes[2], done("Undone: moved PAY-155 to To Do."));
    assert_eq!(t.fake.changes().len(), 2);
}

/// What the other UI wants builds on the change that is taken back.
#[tokio::test(start_paused = true)]
async fn an_undo_also_drops_what_another_ui_built_on_it() {
    let (t, first) = ranking().await;
    let mine = t.start(set_sprint(&["PAY-155"], Some(43))).await;
    let (engine, other) = (t.engine.clone(), Uuid::new_v4());
    let theirs = rank("PAY-155", Some("PAY-163"));
    let theirs = tokio::spawn(async move { engine.act(other, 1, theirs, true).await });
    wait_ms(1).await;

    let undo = t.start(t.latest_undo()).await;

    let outcomes = all(vec![first, mine, theirs, undo]).await;
    assert!(matches!(&outcomes[2], Failed(text) if text.contains("wasn't sent")));
    assert!(matches!(&outcomes[3], Done(text) if text.starts_with("Undone")));
    assert_eq!(t.fake.changes().len(), 2);
    t.assert_order_as_in_jira("at the end").await;
}
