use rusqlite::Connection;

use super::fake::{Reply, after, failing};
use super::*;
use crate::ports::{PortError, not_connected};

fn github_down() -> Reply {
    failing(PortError::Other("GitHub is down.".into()))
}

#[tokio::test(start_paused = true)]
async fn a_sync_fills_the_snapshot() {
    let t = new_engine();
    assert!(t.now().stories.is_empty());

    t.engine.sync().await;

    let now = t.now();
    assert!(now.demo);
    assert_eq!(now.me.name, "Alex");
    assert_eq!(now.columns.len(), 4);
    assert_eq!(now.sprints.len(), 2);
    assert_eq!(now.prs.len(), 5);
    assert_eq!(now.runs.len(), 8);
    assert_eq!(now.sessions.len(), 3);
    assert!(now.synced_at.is_some());
    assert!(now.problems.is_empty());
    assert_eq!(t.engine.busy_sessions(), 0, "its agents are made up");
}

#[tokio::test(start_paused = true)]
async fn a_failing_github_does_not_stop_jira() {
    let t = synced_engine().await;
    t.fake.on_github(github_down());
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;

    t.engine.sync().await;
    t.engine.sync().await;

    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.now().prs.len(), 5);
    assert_eq!(t.now().problems, ["GitHub is down."]);

    t.fake.on_github(Reply::default());
    t.engine.sync().await;
    assert!(t.now().problems.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_slow_source_does_not_hold_back_the_others() {
    let t = new_engine();
    t.fake.on_github(after(400));

    let sync = t.start_sync().await;

    assert_eq!(t.now().stories.len(), 14);
    assert!(t.now().problems.is_empty());
    sync.await.expect("sync");
    assert_eq!(t.now().problems, ["GitHub didn't answer in time."]);
}

#[tokio::test(start_paused = true)]
async fn a_sync_does_not_overwrite_a_pending_move() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        error: Some(PortError::Refused("No.".into())),
        ..after(5)
    });
    let task = t.start(move_to("PAY-142", "Done")).await;
    t.moved_elsewhere("PAY-151", "In Progress", "Done").await;

    t.engine.sync().await;

    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.pending(), ["PAY-142"]);
    assert_eq!(t.column("PAY-151"), "Done");
    assert_eq!(task.await.expect("act"), failed("No."));
    assert_eq!(t.column("PAY-142"), "In Progress");
}

/// Each sync starts before the change and ends after it, with the old data.
#[tokio::test(start_paused = true)]
async fn an_older_sync_does_not_overwrite_a_finished_change() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(10));
    let sync = t.start_sync().await;
    t.act(move_to("PAY-142", "In Review")).await;
    t.act(move_to("PAY-142", "Done")).await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    t.act(rank("PAY-151", Some("PAY-155"))).await;

    sync.await.expect("sync");

    assert_eq!(t.column("PAY-142"), "Done");
    for sprint in [None, Some(42), Some(43)] {
        assert_eq!(t.ranked(sprint), t.ranked_in_jira(sprint).await);
    }
}

#[tokio::test(start_paused = true)]
async fn an_older_sync_does_not_overwrite_what_someone_else_did() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(10));
    let sync = t.start_sync().await;
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    t.act(move_to("PAY-142", "In Review")).await;

    sync.await.expect("sync");

    assert_eq!(t.column("PAY-142"), "Done");
}

/// The sync reads Jira after someone else moved the story on.
#[tokio::test(start_paused = true)]
async fn a_newer_place_wins_over_a_finished_change() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "In Review")).await;
    t.moved_elsewhere("PAY-142", "In Review", "Done").await;
    t.fake.on_fetch(after(10));
    let sync = t.start_sync().await;

    task.await.expect("act");
    sync.await.expect("sync");

    assert_eq!(t.column("PAY-142"), "Done");
}

/// The same, but the sync is done before Jira answers the change.
#[tokio::test(start_paused = true)]
async fn a_newer_place_wins_over_a_late_answer() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "In Review")).await;
    t.moved_elsewhere("PAY-142", "In Review", "Done").await;
    t.engine.sync().await;

    task.await.expect("act");

    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn a_later_sync_shows_that_someone_moved_the_story_back() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.moved_elsewhere("PAY-142", "Done", "In Progress").await;

    t.engine.sync().await;

    assert_eq!(t.column("PAY-142"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn syncs_that_wait_share_the_next_one() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(5));
    let first = t.start_sync().await;
    let second = t.start_sync().await;
    let third = t.start_sync().await;
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;

    for sync in [first, second, third] {
        sync.await.expect("sync");
    }

    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.fake.calls().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_abandoned_sync_does_not_block_the_next() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(5));
    let sync = t.start_sync().await;
    sync.abort();
    t.fake.on_fetch(Reply::default());
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;

    t.engine.sync().await;

    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn revision_grows_with_every_change() {
    let t = new_engine();
    let mut last = t.now().revision;
    let mut grew = |step: &str| {
        let revision = t.now().revision;
        assert!(revision > last, "{step}");
        last = revision;
    };

    t.engine.sync().await;
    grew("sync");
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;
    grew("start");
    task.await.expect("act");
    grew("end");
    t.act(move_to("PAY-999", "Done")).await;
    grew("refusal");
    t.fake.on_github(github_down());
    t.engine.sync().await;
    grew("problem");
}

#[tokio::test(start_paused = true)]
async fn a_start_shows_the_last_data() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    let before = t.now();

    let again = Engine::new(not_connected(), open_store(&t.dir), true);

    let loaded = again.subscribe().borrow().clone();
    let expected = Snapshot {
        revision: loaded.revision,
        ..(*before).clone()
    };
    assert_eq!(*loaded, expected);

    again.sync().await;
    let now = again.subscribe().borrow().clone();
    assert_eq!(now.stories, before.stories);
    let problems = [
        "No connection to Jira yet.",
        "No connection to GitHub yet.",
        "No connection to any agent yet.",
    ];
    assert_eq!(now.problems, problems);
}

#[tokio::test(start_paused = true)]
async fn damaged_rows_are_reported_until_a_sync_replaces_them() {
    let t = synced_engine().await;
    let sql = "UPDATE cache SET json = 'x' WHERE id IN ('10142', 'board')";
    let other = Connection::open(database(&t.dir)).expect("open");
    other.execute(sql, []).expect("damage");

    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);

    let loaded = again.subscribe().borrow().clone();
    assert_eq!(loaded.stories.len(), 13);
    assert_eq!(
        loaded.problems,
        [
            "The saved board settings are damaged. Sync to load them again.",
            "Could not read 1 saved story, so it was skipped.",
        ]
    );
    again.sync().await;
    again.saved().await;
    assert!(again.subscribe().borrow().problems.is_empty());
}
