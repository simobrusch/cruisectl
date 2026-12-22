use super::fake::failing;
use super::*;
use crate::domain::{Actor, LogEntry};
use crate::ports::PortError;

/// What, target and result, oldest first.
fn lines(log: &[LogEntry]) -> Vec<(&str, Option<&str>, &str)> {
    log.iter()
        .rev()
        .map(|e| (e.what.as_str(), e.target.as_deref(), e.result.as_str()))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn every_action_writes_one_entry() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.undo().await;
    t.undo().await;
    t.act(move_to("PAY-133", "Done")).await;
    t.act(set_sprint(&["PAY-160", "PAY-161"], Some(43))).await;
    t.act(rank("PAY-999", Some("PAY-142"))).await;
    t.fake.on_change(failing(PortError::Offline));
    t.act(rank("PAY-142", None)).await;
    t.act(rank("PAY-142", None)).await;

    let now = t.now();
    assert!(now.log.iter().all(|entry| entry.actor == Actor::Me));
    assert_eq!(
        lines(&now.log),
        [
            ("move to Done", Some("PAY-142"), "ok"),
            ("undo: move to In Progress", Some("PAY-142"), "ok"),
            ("undo", None, NOTHING_TO_UNDO),
            (
                "move to Done",
                Some("PAY-133"),
                "PAY-133 needs one more approval first."
            ),
            ("move to Sprint 43", Some("PAY-160, PAY-161"), "ok"),
            (
                "move before PAY-142",
                Some("PAY-999"),
                "Can't find PAY-999."
            ),
            ("move to the end", Some("PAY-142"), OFFLINE),
            ("move to the end", Some("PAY-142"), OFFLINE),
        ]
    );
    let saved = open_store(&t.dir).recent_log(100).expect("read the log");
    assert_eq!(saved.items, now.log);
}

#[tokio::test(start_paused = true)]
async fn a_refused_undo_names_the_story() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    let jira = &t.fake.world.jira;
    jira.set_sprint(&[key("PAY-160")], None)
        .await
        .expect("sprint");
    t.engine.sync().await;

    t.undo().await;

    let text = "PAY-160 is now in the backlog. Someone else moved it.";
    assert_eq!(lines(&t.now().log)[1..], [("undo", Some("PAY-160"), text)]);
}

#[tokio::test(start_paused = true)]
async fn the_snapshot_holds_the_newest_100_entries() {
    let t = synced_engine().await;
    for number in 0..=100 {
        t.act(move_to(&format!("PAY-9{number:03}"), "Done")).await;
    }

    let now = t.now();

    assert_eq!(now.log.len(), 100);
    assert_eq!(now.log[0].target.as_deref(), Some("PAY-9100"));
    let restarted = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    assert_eq!(restarted.subscribe().borrow().log, now.log);
}
