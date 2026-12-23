//! Offline, no answer, and a database that cannot be written.

use jiff::{SignedDuration, Timestamp};
use rusqlite::Connection;

use super::fake::{Reply, after, failing, panicking};
use super::*;
use crate::jira::refused;
use crate::ports::{LoginProblem, PortError};

const UNCLEAR: &str = "PAY-142: Jira didn't answer, so it's unclear whether this worked. The board shows what Jira says now.";

#[tokio::test(start_paused = true)]
async fn offline_change_is_refused() {
    let t = synced_engine().await;
    t.fake.on_change(failing(PortError::Offline));

    let first = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(first, failed(OFFLINE));
    assert_eq!(t.column("PAY-142"), "In Progress");
    assert_eq!(t.now().problems, ["You're offline."]);

    t.fake.on_change(Reply::default());
    let second = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(second, failed(OFFLINE));
    assert_eq!(t.fake.changes().len(), 1);

    t.engine.sync().await;
    let third = t.act(move_to("PAY-142", "Done")).await;

    assert!(t.now().problems.is_empty());
    assert_eq!(third, done("Moved PAY-142 to Done."));
}

#[tokio::test(start_paused = true)]
async fn an_offline_sync_refuses_changes_until_jira_answers() {
    let t = synced_engine().await;
    t.fake.on_fetch(failing(PortError::Offline));
    t.fake.on_github(failing(PortError::Offline));
    t.engine.sync().await;
    assert_eq!(t.now().problems, ["You're offline."]);

    t.fake.on_github(Reply::default());
    t.fake
        .on_fetch(failing(PortError::NoAnswer("Jira is slow.".into())));
    t.engine.sync().await;

    assert_eq!(t.now().problems, ["You're offline.", "Jira is slow."]);
    assert_eq!(t.act(move_to("PAY-142", "Done")).await, failed(OFFLINE));
    assert!(t.fake.changes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn any_answer_of_jira_ends_being_offline() {
    let login = refused(LoginProblem::Rejected);
    let until = Timestamp::now() + SignedDuration::from_secs(60);
    for (error, problems) in [
        (PortError::Busy { until }, vec![]),
        (login.clone(), vec![format!("Jira: {login}")]),
        (PortError::Other("Odd.".into()), vec!["Odd.".to_string()]),
    ] {
        let t = synced_engine().await;
        t.fake.on_fetch(failing(PortError::Offline));
        t.engine.sync().await;

        t.fake.on_fetch(failing(error));
        t.engine.sync().await;

        assert_eq!(t.now().problems, problems);
        let moved = t.act(move_to("PAY-142", "Done")).await;
        assert_eq!(moved, done("Moved PAY-142 to Done."));
    }
}

/// The change was on its way before the sync failed.
#[tokio::test(start_paused = true)]
async fn an_answer_to_a_change_ends_being_offline_too() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let moving = t.start(move_to("PAY-142", "Done")).await;
    t.fake.on_fetch(failing(PortError::Offline));
    t.engine.sync().await;
    assert_eq!(t.now().problems, ["You're offline."]);

    moving.await.expect("act");

    assert!(t.now().problems.is_empty(), "{:?}", t.now().problems);
}

#[tokio::test(start_paused = true)]
async fn a_timeout_after_jira_took_the_change_shows_it_and_can_be_undone() {
    let t = synced_engine().await;
    t.fake.on_change(after(60));

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
    assert_eq!(t.column("PAY-142"), "Done");
    assert!(t.pending().is_empty());

    t.fake.on_change(Reply::default());
    let undone = t.undo().await;
    assert_eq!(undone, done("Undone: moved PAY-142 to In Progress."));
}

#[tokio::test(start_paused = true)]
async fn a_timeout_before_jira_took_the_change_goes_back() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        error: Some(PortError::Other("lost".into())),
        ..after(60)
    });

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, failed(UNCLEAR));
    assert_eq!(t.column("PAY-142"), "In Progress");
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// A sync from before the action has older data, so the check needs its own.
#[tokio::test(start_paused = true)]
async fn a_timeout_does_not_trust_a_sync_that_was_already_running() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(19));
    t.fake.on_change(after(60));
    // The sync runs until second 19, the action times out at second 20.
    let sync = t.start_sync().await;
    let action = t.start(move_to("PAY-142", "Done")).await;

    sync.await.expect("sync");
    assert_eq!(t.pending(), ["PAY-142"]);
    assert_eq!(t.column("PAY-142"), "Done");

    assert_eq!(action.await.expect("act"), done("Moved PAY-142 to Done."));
    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.fake.calls().iter().filter(|c| *c == "fetch").count(), 3);
}

#[tokio::test(start_paused = true)]
async fn without_any_answer_the_user_is_told_to_sync() {
    let t = synced_engine().await;
    let text = "PAY-142: Jira didn't answer, so it's unclear whether this worked. Sync to check.";
    t.fake.on_fetch(after(60));

    for reply in [after(60), panicking()] {
        t.fake.on_change(reply);
        let outcome = t.act(move_to("PAY-142", "Done")).await;

        assert_eq!(outcome, failed(text));
        assert_eq!(t.column("PAY-142"), "In Progress");
        assert!(t.pending().is_empty());
    }
}

/// The order is in doubt, but Jira does not answer anyway.
#[tokio::test(start_paused = true)]
async fn an_unanswered_sync_is_not_asked_twice() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(400));
    t.fake.on_change(after(5));
    let sync = t.start_sync().await;
    // Two at once put the order in doubt.
    t.start(rank("PAY-142", None)).await;
    t.start(rank("PAY-151", None)).await;

    wait_ms(300_000).await;

    assert!(sync.is_finished());
    assert_eq!(t.now().problems, ["Jira didn't answer in time."]);
}

#[tokio::test(start_paused = true)]
async fn a_broken_database_does_not_lose_the_action() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;
    let other = Connection::open(database(&t.dir)).expect("open");
    other
        .execute_batch("ALTER TABLE cache RENAME TO c; ALTER TABLE action_log RENAME TO l;")
        .expect("break");

    let outcome = task.await.expect("act");
    t.engine.saved().await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.now().log.len(), 1);
    let problems = t.now().problems.clone();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems.iter().all(|p| p.starts_with("Could not save ")));

    other
        .execute_batch("ALTER TABLE c RENAME TO cache; ALTER TABLE l RENAME TO action_log;")
        .expect("repair");
    t.act(move_to("PAY-142", "In Review")).await;
    assert!(t.now().problems.is_empty());
}

#[tokio::test(start_paused = true)]
async fn texts_from_outside_become_one_plain_line() {
    let t = synced_engine().await;
    let nasty = format!("No.\n\u{1b}[31mred\t{}", "x".repeat(1_000));
    t.fake.on_change(failing(PortError::Refused(nasty.clone())));
    t.fake.on_github(failing(PortError::Other(nasty)));

    let outcome = t.act(move_to("PAY-142", "Done")).await;
    t.engine.sync().await;

    let Failed(text) = outcome else {
        panic!("{outcome:?}")
    };
    let now = t.now();
    for text in [&text, &now.log[0].result, &now.problems[0]] {
        assert!(text.starts_with("No. [31mred x"), "{text}");
        assert!(text.chars().count() <= 301, "{text}");
        assert!(!text.chars().any(char::is_control), "{text}");
    }
}

/// Makes the action log fail, or work again.
fn rename_log(t: &Setup, from: &str, to: &str) {
    let other = Connection::open(database(&t.dir)).expect("open");
    let sql = format!("ALTER TABLE {from} RENAME TO {to}");
    other.execute_batch(&sql).expect("rename");
}

fn saved_targets(t: &Setup) -> Vec<Option<String>> {
    let log = open_store(&t.dir).recent_log(100).expect("read the log");
    log.items.into_iter().rev().map(|e| e.target).collect()
}

fn warns_about_the_log(t: &Setup) -> bool {
    let problems = &t.now().problems;
    problems
        .iter()
        .any(|p| p.starts_with("Could not save the action log"))
}

#[tokio::test(start_paused = true)]
async fn log_entries_that_could_not_be_saved_are_saved_first_next_time() {
    let t = synced_engine().await;
    rename_log(&t, "action_log", "gone");
    t.act(move_to("PAY-142", "Done")).await;
    t.act(move_to("PAY-151", "Done")).await;
    assert!(warns_about_the_log(&t));

    rename_log(&t, "gone", "action_log");
    t.act(move_to("PAY-142", "In Review")).await;

    let targets = ["PAY-142", "PAY-151", "PAY-142"].map(|key| Some(key.to_string()));
    assert_eq!(saved_targets(&t), targets);
    assert_eq!(t.now().log.len(), 3);
    assert!(!warns_about_the_log(&t));
}

#[tokio::test(start_paused = true)]
async fn a_sync_saves_the_missing_log_entries_too() {
    let t = synced_engine().await;
    rename_log(&t, "action_log", "gone");
    t.act(move_to("PAY-142", "Done")).await;

    t.engine.sync().await;
    t.engine.saved().await;
    assert!(warns_about_the_log(&t), "still not saved");

    rename_log(&t, "gone", "action_log");
    t.engine.sync().await;
    t.engine.saved().await;

    assert_eq!(saved_targets(&t), [Some("PAY-142".to_string())]);
    assert!(!warns_about_the_log(&t));
    t.engine.sync().await;
    t.engine.saved().await;
    assert_eq!(saved_targets(&t).len(), 1, "saved only once");
}

/// Only the second entry cannot be saved.
#[tokio::test(start_paused = true)]
async fn entries_after_one_that_fails_keep_their_order() {
    let t = synced_engine().await;
    let other = Connection::open(database(&t.dir)).expect("open");
    let block = "CREATE TRIGGER block BEFORE INSERT ON action_log
        WHEN NEW.entry LIKE '%PAY-151%' BEGIN SELECT RAISE(ABORT, 'blocked'); END";
    other.execute_batch(block).expect("block");
    for key in ["PAY-142", "PAY-151", "PAY-155"] {
        t.act(move_to(key, "In Review")).await;
    }
    assert_eq!(saved_targets(&t), [Some("PAY-142".to_string())]);
    assert!(warns_about_the_log(&t));

    other.execute_batch("DROP TRIGGER block").expect("unblock");
    t.engine.sync().await;
    t.engine.saved().await;

    let targets = ["PAY-142", "PAY-151", "PAY-155"].map(|key| Some(key.to_string()));
    assert_eq!(saved_targets(&t), targets);
}
