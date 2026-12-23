//! What a stop saves of the board, so that the next start doesn't take old
//! stories for new ones.

use rusqlite::Connection;

use super::*;

fn rename_cache(dir: &TempDir, from: &str, to: &str) {
    let other = Connection::open(database(dir)).expect("open");
    let sql = format!("ALTER TABLE {from} RENAME TO {to}");
    other.execute_batch(&sql).expect("rename");
}

fn after_a_restart(t: &Setup) -> Arc<Snapshot> {
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    engine.subscribe().borrow().clone()
}

#[tokio::test(start_paused = true)]
async fn a_stop_saves_the_board_that_could_not_be_saved_before() {
    let t = synced_engine().await;
    rename_cache(&t.dir, "cache", "gone");
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;
    t.engine.sync().await;
    t.engine.saved().await;
    assert_eq!(t.now().problems.len(), 1, "{:?}", t.now().problems);
    rename_cache(&t.dir, "gone", "cache");

    t.engine.give_up_running();
    t.engine.saved().await;

    let next = after_a_restart(&t);
    assert_eq!(next.synced_at, t.now().synced_at);
    assert_eq!(next.stories, t.now().stories);
}

/// The engine never had the story, but the disk still has it.
#[tokio::test(start_paused = true)]
async fn a_stop_does_not_replace_a_board_that_could_not_be_read() {
    let t = synced_engine().await;
    t.engine.saved().await;
    let stories = t.now().stories.clone();
    let other = Connection::open(database(&t.dir)).expect("open");
    let wrap = |from: &str, to: &str| {
        let sql = "UPDATE cache SET json = replace(json, ?1, ?2) WHERE id = '10142'";
        assert_eq!(other.execute(sql, [from, to]).expect("update"), 1);
    };
    wrap("PAY-142", "PAY-142\"");
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    assert_eq!(engine.subscribe().borrow().problems.len(), 1);
    assert_eq!(engine.subscribe().borrow().stories.len(), stories.len() - 1);

    engine.give_up_running();
    engine.saved().await;

    wrap("PAY-142\"", "PAY-142");
    assert_eq!(after_a_restart(&t).stories, stories);
}
