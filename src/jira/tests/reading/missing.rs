//! What the engine keeps of its own because a part could not be read.

use std::sync::Arc;

use tempfile::TempDir;

use super::*;
use crate::domain::Snapshot;
use crate::engine::Engine;
use crate::ports::{Part, Ports, not_connected};
use crate::store::Store;

const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
const CONFIGURATION: &str = "/rest/agile/1.0/board/7/configuration";
const SPRINTS: &str = "/rest/agile/1.0/board/7/sprint";
const SPRINT_2: &str = "/rest/software/1.0/board/7/sprint/2/issue";

#[tokio::test(start_paused = true)]
async fn each_part_that_fails_is_missing() {
    for (path, part) in [
        (CONFIGURATION, Part::Columns),
        (SPRINTS, Part::Sprints),
        (SPRINT_2, Part::Stories(Some(2))),
        (BACKLOG, Part::Stories(None)),
    ] {
        let (reader, _) = Reader::with(Data::scrum()).await;
        // The board is due again too.
        advance(Duration::from_secs(60 * 60)).await;
        reader.fake.edit(|data| {
            data.broken.insert(path.into(), trouble());
        });

        assert_eq!(reader.next().await.missing, [part], "{path}");
    }
}

/// The engine knows only sprints and the backlog.
#[tokio::test(start_paused = true)]
async fn the_list_of_a_board_without_sprints_counts_as_the_backlog() {
    let data = Data {
        kind: "simple",
        features: vec!["BACKLOG"],
        ..Data::kanban()
    };
    let (reader, _) = Reader::with(data).await;
    for list in ["issue", "backlog"] {
        reader.fake.edit(|data| data.broken.clear());
        reader.next().await;
        reader.break_list(list, trouble());

        let missing = reader.next().await.missing;

        assert_eq!(missing, [Part::Stories(None)], "{list}");
    }
}

/// Otherwise the engine would think that the list is still missing.
#[tokio::test(start_paused = true)]
async fn the_end_of_a_failure_is_news_even_with_the_same_stories() {
    let (reader, _) = Reader::with(Data::scrum()).await;
    reader.break_list("backlog", trouble());
    let failed = reader.next().await;
    assert_eq!(failed.missing, [Part::Stories(None)]);
    assert!(failed.data.is_some(), "it began to be missing");
    assert_eq!(reader.next().await.data, None, "as before");
    reader.fake.edit(|data| data.broken.clear());

    let fetched = reader.next().await;

    assert_eq!(fetched.missing, []);
    assert!(fetched.data.is_some());
}

/// A start of the engine with the board that it saved before.
async fn board_after_start(dir: &TempDir, jira: JiraCloud) -> Arc<Snapshot> {
    let ports = Ports {
        jira: Arc::new(jira),
        ..not_connected()
    };
    let store = Store::open(&dir.path().join("data.db")).expect("open");
    let engine = Engine::new(ports, store, false);
    engine.sync().await;
    engine.saved().await;
    engine.subscribe().borrow().clone()
}

fn keys(board: &Snapshot) -> Vec<&str> {
    let mut keys: Vec<&str> = board.stories.iter().map(|x| x.key.0.as_str()).collect();
    keys.sort_unstable();
    keys
}

/// After the start, the client has no old stories of its own.
#[tokio::test(start_paused = true)]
async fn a_list_that_fails_after_the_start_keeps_its_stories_on_the_board() {
    let dir = tempfile::tempdir().expect("temp dir");
    let all = ["PAY-1", "PAY-2", "PAY-3", "PAY-4"];
    let before = board_after_start(&dir, Reader::new(Data::scrum()).jira).await;
    assert_eq!(keys(&before), all);
    let reader = Reader::new(Data::scrum());
    reader.break_list("backlog", trouble());
    reader
        .fake
        .edit(|data| data.set(1, "summary", json!("New")));

    let after = board_after_start(&dir, reader.jira).await;

    assert_eq!(keys(&after), all);
    let first = after.stories.iter().find(|story| story.key.0 == "PAY-1");
    assert_eq!(first.expect("a story").title, "New");
    let text = "Could not update the backlog: Jira has a problem (error 500). Try again later.";
    assert!(after.problems.iter().any(|x| x == text), "{after:?}");
}
