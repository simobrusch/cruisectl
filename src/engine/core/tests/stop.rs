//! The engine stops while Jira is still answering.

use super::fake::{Reply, after};
use super::*;
use crate::engine::change::Progress;
use crate::engine::sync::Round;
use crate::ports::PortError;

const UNCLEAR: &str =
    "PAY-142: Jira didn't answer, so it's unclear whether this worked. Sync to check.";
const STOPPING: &str = "The engine is stopping.";

async fn saved_log(t: &Setup) -> Vec<String> {
    t.engine.saved().await;
    let log = open_store(&t.dir).recent_log(100).expect("read the log");
    log.items.into_iter().map(|entry| entry.result).collect()
}

#[tokio::test(start_paused = true)]
async fn a_running_action_ends_as_unclear() {
    let t = synced_engine().await;
    t.fake.on_change(after(10_000));
    let task = t.start(move_to("PAY-142", "Done")).await;

    t.engine.give_up_running();

    assert!(t.pending().is_empty());
    assert_eq!(saved_log(&t).await, [UNCLEAR]);
    // The caller hears it at once, long before the time limit.
    wait_ms(1).await;
    assert!(task.is_finished());
    assert_eq!(task.await.expect("act"), failed(UNCLEAR));
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_is_cut_off_says_what_was_done() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(after(1));
    let task = t.start(t.latest_undo()).await;
    t.fake.on_change(after(10));
    wait_ms(2_000).await;
    let sent = t.fake.changes();
    assert_eq!(sent.last().expect("call"), "rank PAY-157: PAY-158");

    t.engine.give_up_running();

    let text = "Only partly undone. PAY-157 before PAY-158: Jira didn't answer, so it's unclear \
                whether this worked. Sync to check. Done: PAY-155, PAY-157 to Sprint 42. \
                Not done: PAY-155 before PAY-157.";
    assert_eq!(task.await.expect("act"), failed(text));
    wait_ms(60_000).await;
    assert_eq!(t.fake.changes(), sent);
}

/// Stops while the engine looks at Jira before it says how the change ended.
async fn stopped_during_the_check(t: &Setup, task: JoinHandle<ActionOutcome>) -> ActionOutcome {
    let fetches = t.fetches();
    t.fake.on_fetch(after(10));
    wait_ms(5_100).await;
    assert_eq!(t.fetches(), fetches + 1);
    assert!(!task.is_finished());

    t.engine.give_up_running();

    let outcome = task.await.expect("act");
    let result = match &outcome {
        Failed(why) => why,
        _ => "ok",
    };
    assert_eq!(saved_log(t).await[0], result);
    outcome
}

#[tokio::test(start_paused = true)]
async fn a_step_that_was_not_sent_is_not_done() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    t.elsewhere(set_sprint(&["PAY-158"], None)).await;
    t.engine.sync().await;

    let outcome = stopped_during_the_check(&t, task).await;

    let text = "Only partly undone. Someone else moved a story in the meantime. \
                Done: PAY-155, PAY-157 to Sprint 42. \
                Not done: PAY-157 before PAY-158; PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn a_rank_that_jira_took_is_done() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(rank("PAY-151", Some("PAY-157"))).await;
    t.elsewhere(set_sprint(&["PAY-157"], None)).await;
    t.engine.sync().await;

    let outcome = stopped_during_the_check(&t, task).await;

    assert_eq!(outcome, done("Moved PAY-151 before PAY-157."));
}

#[tokio::test(start_paused = true)]
async fn steps_after_one_that_jira_took_are_not_done() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(after(1));
    let task = t.start(t.latest_undo()).await;
    t.fake.on_change(after(5));
    wait_ms(1_100).await;
    t.elsewhere(set_sprint(&["PAY-158"], None)).await;
    t.engine.sync().await;

    let outcome = stopped_during_the_check(&t, task).await;

    let text = "Only partly undone. \
                Done: PAY-155, PAY-157 to Sprint 42; PAY-157 before PAY-158. \
                Not done: PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_error_keeps_its_reason() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        takes: 1,
        error: Some(PortError::Other("Jira is confused.".into())),
        ..after(5)
    });
    let two = set_sprint(&["PAY-160", "PAY-161"], Some(43));
    let task = t.start(two).await;

    let outcome = stopped_during_the_check(&t, task).await;

    let text = "PAY-160, PAY-161: Jira is confused. Some stories may have moved. Sync to check.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn an_action_without_a_caller_is_logged_too() {
    let t = synced_engine().await;
    t.fake.on_change(after(10));
    let task = t.start(move_to("PAY-142", "Done")).await;
    task.abort();

    t.engine.give_up_running();
    wait_ms(60_000).await;

    assert!(t.pending().is_empty());
    assert_eq!(saved_log(&t).await, [UNCLEAR]);
}

/// Jira's answers to an action and to a sync are there right after the stop.
#[tokio::test(start_paused = true)]
async fn a_late_answer_changes_nothing() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;
    t.moved_elsewhere("PAY-151", "In Progress", "Done").await;
    t.fake.on_fetch(after(5));
    t.fake.on_github(after(5));
    t.fake.on_agents(after(5));
    let sync = t.start_sync().await;
    // Past the answers, but nobody has looked at them yet.
    tokio::time::advance(Duration::from_secs(6)).await;

    t.engine.give_up_running();
    let stopped = t.now();
    sync.await.expect("sync");
    wait_ms(60_000).await;

    assert_eq!(task.await.expect("act"), failed(UNCLEAR));
    assert_eq!(t.now(), stopped);
    assert_eq!(saved_log(&t).await, [UNCLEAR]);
    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let saved = again.subscribe().borrow().stories.clone();
    assert_eq!(saved, stopped.stories);
}

#[tokio::test(start_paused = true)]
async fn nothing_new_starts_after_a_stop() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.engine.give_up_running();
    let calls = t.fake.calls();
    let synced_at = t.now().synced_at;

    let actions = [
        move_to("PAY-151", "Done"),
        move_to("PAY-999", "Done"),
        t.latest_undo(),
    ];
    for action in actions {
        assert_eq!(t.act(action).await, failed(STOPPING));
    }
    let unconfirmed = move_to("PAY-129", "Done");
    let outcome = t.engine.act(t.me, 0, unconfirmed, false).await;
    assert_eq!(outcome, failed(STOPPING));
    t.engine.sync().await;

    assert_eq!(t.fake.calls(), calls);
    assert_eq!(t.now().synced_at, synced_at);
}

#[tokio::test(start_paused = true)]
async fn a_second_stop_or_an_idle_one_changes_nothing() {
    let idle = synced_engine().await;
    let before = idle.now();
    idle.engine.give_up_running();
    assert_eq!(idle.now(), before);

    let t = synced_engine().await;
    t.fake.on_change(Reply {
        wait: Duration::from_secs(10),
        ..Reply::default()
    });
    let first = t.start(move_to("PAY-142", "Done")).await;
    let second = t.start(rank("PAY-151", None)).await;
    t.engine.give_up_running();
    let stopped = t.now();

    t.engine.give_up_running();

    assert_eq!(t.now(), stopped);
    assert_eq!(saved_log(&t).await.len(), 2);
    for task in [first, second] {
        assert!(matches!(task.await.expect("act"), Failed(_)));
    }
}

/// With several threads, the stop can come between any two looks at the state.
#[tokio::test(start_paused = true)]
async fn a_stop_just_before_a_call_keeps_it_from_jira() {
    let t = synced_engine().await;
    let id = begin(&t, move_to("PAY-142", "Done"));
    let step = t.engine.next_step(id).expect("step");

    t.engine.give_up_running();

    assert!(t.engine.call(id, &step).await.is_err());
    assert!(t.fake.changes().is_empty());
    let text = "This wasn't sent to Jira. Nothing was changed.";
    assert_eq!(t.engine.finish(id, Round::default()), failed(text));
    assert_eq!(saved_log(&t).await, [text]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_jira_took_completely_ends_as_done() {
    let t = synced_engine().await;
    let id = begin(&t, move_to("PAY-142", "Done"));
    let state = || t.engine.lock();
    state().answered(id, Progress::Taken);
    state().step_done(id, false);

    t.engine.give_up_running();

    assert_eq!(saved_log(&t).await, ["ok"]);
    assert_eq!(
        t.engine.finish(id, Round::default()),
        done("Moved PAY-142 to Done.")
    );
}

#[tokio::test(start_paused = true)]
async fn a_stop_between_two_steps_does_not_count_the_next_one() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    let id = begin(&t, t.latest_undo());
    let state = || t.engine.lock();
    state().answered(id, Progress::Taken);
    state().step_done(id, false);

    t.engine.give_up_running();

    let text = "Only partly undone. Done: PAY-155 to Sprint 42. Not done: PAY-155 before PAY-157.";
    assert_eq!(t.engine.finish(id, Round::default()), failed(text));
}

fn begin(t: &Setup, action: Action) -> u64 {
    let begun = t.engine.lock().begin(t.me, 0, action, true);
    begun.expect("begin")
}
