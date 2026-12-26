//! Fetches that take long, bring nothing new, or miss a part.

use jiff::{SignedDuration, Timestamp};
use rusqlite::Connection;

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::Sprint;
use crate::ports::{Ask, Fetched, JiraData, Part};

fn busy(seconds: i64) -> Reply {
    let until = Timestamp::now() + SignedDuration::from_secs(seconds);
    failing(PortError::Busy { until })
}

async fn jira_data(t: &Setup) -> JiraData {
    let ask = Ask::everything();
    let answer = t.fake.world.jira.fetch(&ask).await;
    answer.expect("answer").data.expect("data")
}

fn take(t: &Setup, data: Option<JiraData>, missing: &[Part]) {
    t.engine.change(|state| {
        state.begin_fetch();
        state.next_ask();
        state.take_jira(Ok(Fetched {
            data,
            missing: missing.to_vec(),
            cut: Vec::new(),
            problems: vec!["Sprint 43 couldn't be read.".into()],
        }));
    });
}

/// Fails every attempt to save an item. The age is saved as `meta`.
fn lock_the_saved_items(t: &Setup) {
    let other = Connection::open(database(&t.dir)).expect("open");
    let block = "CREATE TRIGGER a BEFORE INSERT ON cache WHEN NEW.kind <> 'meta'
            BEGIN SELECT RAISE(FAIL, 'locked'); END;
        CREATE TRIGGER b BEFORE DELETE ON cache BEGIN SELECT RAISE(FAIL, 'locked'); END;";
    other.execute_batch(block).expect("lock");
}

#[tokio::test(start_paused = true)]
async fn a_fetch_without_news_saves_and_publishes_nothing_but_the_age() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.engine.sync().await;
    // The time of the move is news, which has to be on the disk before the lock.
    t.engine.saved().await;
    let before = t.now();
    let mut updates = t.engine.subscribe();
    updates.mark_unchanged();
    lock_the_saved_items(&t);

    t.engine.sync().await;
    t.engine.saved().await;

    assert!(!updates.has_changed().expect("open"), "nothing published");
    let now = t.now();
    assert_eq!(now.revision, before.revision);
    assert!(now.synced_at > before.synced_at);
    assert!(now.problems.is_empty(), "{:?}", now.problems);
}

fn saved_age(t: &Setup) -> Option<Timestamp> {
    let meta = open_store(&t.dir).load_meta().expect("load");
    meta.expect("meta").synced_at
}

#[tokio::test(start_paused = true)]
async fn the_age_alone_is_saved_every_five_minutes_and_at_the_end() {
    let t = synced_engine().await;
    let first = saved_age(&t);
    assert_eq!(first, t.now().synced_at);
    for _ in 0..14 {
        wait_ms(20_000).await;
        t.engine.sync().await;
        t.engine.saved().await;
        assert_eq!(saved_age(&t), first);
    }

    wait_ms(20_000).await;
    t.engine.sync().await;
    t.engine.saved().await;
    let second = saved_age(&t);
    assert_eq!(second, t.now().synced_at);
    assert!(second > first);

    wait_ms(20_000).await;
    t.engine.sync().await;
    t.engine.saved().await;
    assert_eq!(saved_age(&t), second);
    t.engine.give_up_running();
    t.engine.saved().await;
    assert_eq!(saved_age(&t), t.now().synced_at);
}

/// News are saved with their age, so that starts a new five minutes.
#[tokio::test(start_paused = true)]
async fn news_are_saved_at_once_with_their_age() {
    let t = synced_engine().await;
    wait_ms(200_000).await;
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    t.engine.sync().await;
    t.engine.saved().await;
    let saved = saved_age(&t);
    assert_eq!(saved, t.now().synced_at);

    wait_ms(200_000).await;
    t.engine.sync().await;
    t.engine.saved().await;

    assert_eq!(saved_age(&t), saved);
}

/// Without news, but the last ones are not saved yet.
#[tokio::test(start_paused = true)]
async fn what_could_not_be_saved_is_saved_with_the_next_fetch() {
    let t = new_engine();
    let other = Connection::open(database(&t.dir)).expect("open");
    let rename = |from, to| {
        let sql = format!("ALTER TABLE {from} RENAME TO {to}");
        other.execute_batch(&sql).expect("rename");
    };
    rename("cache", "gone");
    t.engine.sync().await;
    t.engine.saved().await;
    assert_eq!(t.now().problems.len(), 3, "{:?}", t.now().problems);

    rename("gone", "cache");
    t.engine.sync().await;
    t.engine.saved().await;

    assert!(t.now().problems.is_empty(), "{:?}", t.now().problems);
    let again = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let loaded = again.subscribe().borrow().clone();
    assert_eq!(loaded.stories, t.now().stories);
    assert_eq!((loaded.prs.len(), loaded.sessions.len()), (5, 3));
}

#[tokio::test(start_paused = true)]
async fn one_missing_part_keeps_the_old_data_of_that_part() {
    let first = synced_engine().await;
    let fake = first.fake.clone();
    let engine = Engine::new(fake.ports(), open_store(&first.dir), true);
    let t = Setup { engine, ..first };
    let before = t.now();
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    let mut data = jira_data(&t).await;
    data.stories.retain(|story| story.sprint != Some(43));
    data.columns.clear();
    data.sprints.clear();
    let missing = [Part::Columns, Part::Sprints, Part::Stories(Some(43))];

    take(&t, Some(data), &missing);

    let now = t.now();
    assert_eq!(now.stories.len(), before.stories.len());
    assert_eq!(t.ranked(Some(43)), ranked(before.stories.clone(), Some(43)));
    assert_eq!(
        (&now.columns, &now.sprints),
        (&before.columns, &before.sprints)
    );
    assert_eq!(t.column("PAY-142"), "Done", "the other parts are new");
    assert_eq!(now.problems, ["Sprint 43 couldn't be read."]);

    // The next answer is "nothing new", after a change of ours.
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    t.act(move_to("PAY-160", "In Progress")).await;
    let ours = t.now().stories.clone();
    take(&t, None, &[]);
    let shown = |name: &str| ours.iter().find(|s| s.key == key(name)).cloned();
    for name in t.ranked(Some(43)) {
        if name != "PAY-160" {
            assert_eq!(Some(t.story(&name)), shown(&name));
        }
    }
}

/// The story went to another list while the pages were read.
#[tokio::test(start_paused = true)]
async fn a_story_that_left_the_missing_part_is_not_there_twice() {
    let t = synced_engine().await;
    let name = t.ranked(Some(43)).swap_remove(0);
    t.elsewhere(set_sprint(&[&name], None)).await;
    let mut data = jira_data(&t).await;
    data.stories.retain(|story| story.sprint != Some(43));

    take(&t, Some(data), &[Part::Stories(Some(43))]);

    assert_eq!(t.story(&name).sprint, None);
    assert_eq!(t.now().stories.len(), 14);
}

#[tokio::test(start_paused = true)]
async fn duplicates_are_removed_by_issue_id() {
    let t = synced_engine().await;
    let mut data = jira_data(&t).await;
    let at = data.stories.iter().position(|s| s.key == key("PAY-142"));
    let old = data.stories[at.expect("story")].clone();
    // Read again on a later page, by when it had another key and status.
    data.stories.push(Story {
        key: key("SHOP-1"),
        status: status("Done"),
        ..old
    });
    let twice: Vec<Sprint> = [&data.sprints[..], &data.sprints[..]].concat();
    data.sprints = twice;

    take(&t, Some(data), &[]);

    let now = t.now();
    assert_eq!(now.stories.len(), 14);
    assert_eq!(now.sprints.len(), 2);
    assert_eq!(t.status("SHOP-1"), "Done", "the later one is newer");
    assert_eq!(now.problems, ["Sprint 43 couldn't be read."]);
}

#[tokio::test(start_paused = true)]
async fn a_fetch_may_take_minutes_but_not_forever() {
    let t = synced_engine().await;
    t.fake.on_fetch(after(290));
    t.engine.sync().await;
    assert!(t.now().problems.is_empty(), "{:?}", t.now().problems);

    t.fake.on_fetch(after(310));
    t.engine.sync().await;
    assert_eq!(t.now().problems, ["Jira didn't answer in time."]);
}

/// The change ends without the check, which goes on.
#[tokio::test(start_paused = true)]
async fn a_change_does_not_wait_for_a_long_fetch() {
    let t = synced_engine().await;
    t.fake.on_change(after(60));
    t.fake.on_fetch(after(100));
    let start = tokio::time::Instant::now();

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    let text = "PAY-142: Jira didn't answer, so it's unclear whether this worked. Sync to check.";
    assert_eq!(outcome, failed(text));
    assert_eq!(start.elapsed().as_secs(), 40);
    assert_eq!(t.column("PAY-142"), "In Progress");
    wait_ms(90_000).await;
    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn changes_are_tried_while_jira_wants_a_pause_but_not_checked() {
    let t = synced_engine().await;
    t.fake.on_fetch(busy(60));
    t.engine.sync().await;
    t.fake.on_fetch(Reply::default());

    let done_text = t.act(move_to("PAY-142", "Done")).await;
    assert_eq!(done_text, done("Moved PAY-142 to Done."));
    t.fake.on_change(failing(PortError::Other("Lost.".into())));
    let unclear = t.act(move_to("PAY-151", "Done")).await;

    let text = "PAY-151: Lost. It's unclear whether this worked. Sync to check.";
    assert_eq!(unclear, failed(text));
    assert_eq!(t.fetches(), 2, "no check during the pause");
    wait_ms(61_000).await;
    t.engine.sync().await;
    assert_eq!(t.fetches(), 3);
}

/// Each of these changes is checked with a fetch.
#[tokio::test(start_paused = true)]
async fn checks_keep_their_distance_too() {
    let t = polite_engine().await;
    t.fake.on_change(failing(PortError::Other("Lost.".into())));
    let start = tokio::time::Instant::now();

    for _ in 0..3 {
        t.act(move_to("PAY-142", "Done")).await;
    }

    assert_eq!(t.fetches(), 4);
    assert_eq!(start.elapsed().as_secs(), 6);
}

/// The first fetch can't tell the order. Before the second one may begin,
/// another change goes to the same list, so that it couldn't tell either.
#[tokio::test(start_paused = true)]
async fn the_second_look_waits_for_changes_that_begin_during_the_pause() {
    let t = polite_engine().await;
    wait_ms(5_000).await;
    t.fake.on_change(after(2));
    t.fake.on_fetch(after(3));
    let first = t.start(rank("PAY-155", None)).await;
    let sync = t.start_sync().await;
    wait_ms(4_000).await;
    assert_eq!(first.await.expect("act"), done("Moved PAY-155 to the end."));
    t.fake.on_fetch(Reply::default());
    t.fake.on_change(after(5));

    let second = t.start(rank("PAY-151", None)).await;
    wait_ms(3_000).await;
    assert_eq!(t.fetches(), 2, "the second look waits for the change");
    sync.await.expect("sync");
    second.await.expect("act");
    wait_ms(3_000).await;

    assert_eq!(t.fetches(), 3);
    t.assert_order_as_in_jira("at the end").await;
}
