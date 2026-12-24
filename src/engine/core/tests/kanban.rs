//! Boards without sprints, from the engine down to a small Jira.

use tempfile::tempdir;

use super::*;
use crate::demo;
use crate::domain::{BoardKind, ON_BOARD, StatusId};
use crate::jira::fake::data::Data;
use crate::jira::fake::{self as jira, Fake as Jira};
use crate::ports::Ports;

const BOARD: Option<u64> = Some(ON_BOARD);

struct Kanban {
    engine: Engine,
    jira: Jira,
    me: Uuid,
    dir: TempDir,
}

impl Kanban {
    async fn with(data: Data) -> Self {
        let jira = Jira::start();
        jira.hold(data);
        let dir = tempdir().expect("temp dir");
        let ports = Ports {
            jira: Arc::new(jira::cloud(&jira)),
            ..demo::ports(jiff::Timestamp::UNIX_EPOCH)
        };
        let engine = Engine::with_pause(ports, open_store(&dir), false, Duration::ZERO);
        engine.sync().await;
        let me = Uuid::new_v4();
        Self {
            engine,
            jira,
            me,
            dir,
        }
    }

    fn now(&self) -> Arc<Snapshot> {
        self.engine.subscribe().borrow().clone()
    }

    async fn act(&self, action: Action, confirmed: bool) -> ActionOutcome {
        self.engine.act(self.me, 0, action, confirmed).await
    }

    async fn undo(&self) -> ActionOutcome {
        let offer = self.engine.undo_offer(self.me).expect("an undo");
        self.act(Action::undo(offer.change), true).await
    }

    fn shown(&self, list: Option<u64>) -> Vec<String> {
        ranked(self.now().stories.clone(), list)
    }

    /// The stories of a list as Jira has them.
    fn really(&self, list: Option<u64>) -> Vec<String> {
        self.jira.edit(|data| {
            let issues = data.issues.iter().filter(|x| x.sprint == list);
            issues.map(|x| x.key.clone()).collect()
        })
    }

    fn assert_lists(&self, board: &[&str], backlog: &[&str]) {
        for (list, names) in [(BOARD, board), (None, backlog)] {
            assert_eq!(self.shown(list), names, "{list:?}");
            assert_eq!(self.really(list), names, "{list:?} in Jira");
        }
    }

    fn log(&self) -> Vec<String> {
        let now = self.now();
        now.log.iter().map(|entry| entry.what.clone()).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn stories_go_to_the_board_and_an_undo_puts_them_back() {
    let t = Kanban::with(Data::team_kanban()).await;
    assert_eq!(t.now().board, BoardKind::ColumnsAndBacklog);
    t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);

    let there = t.act(set_sprint(&["PAY-3"], BOARD), true).await;

    assert_eq!(there, done("Moved PAY-3 to the board."));
    t.assert_lists(&["PAY-1", "PAY-2", "PAY-3"], &["PAY-4"]);
    t.engine.sync().await;
    t.assert_lists(&["PAY-1", "PAY-2", "PAY-3"], &["PAY-4"]);

    let back = t.undo().await;

    assert_eq!(back, done("Undone: moved PAY-3 to the backlog."));
    t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);
    t.engine.sync().await;
    t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);
    assert!(t.log().iter().any(|text| text.contains("to the board")));
}

#[tokio::test(start_paused = true)]
async fn a_story_goes_to_the_backlog_and_an_undo_restores_its_place() {
    let t = Kanban::with(Data::team_kanban()).await;

    let there = t.act(set_sprint(&["PAY-1"], None), true).await;
    assert_eq!(there, done("Moved PAY-1 to the backlog."));
    t.assert_lists(&["PAY-2"], &["PAY-3", "PAY-4", "PAY-1"]);

    let back = t.undo().await;

    assert_eq!(back, done("Undone: moved PAY-1 to the board."));
    t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);
}

/// Its backlog is a status, so the way back is one too.
#[tokio::test(start_paused = true)]
async fn a_column_is_left_and_an_undo_leads_back_into_it() {
    let t = Kanban::with(Data::kanban_with_backlog()).await;
    let is_in_backlog = |name: &str| {
        let now = t.now();
        let mut stories = now.stories.iter();
        let story = stories.find(|story| story.key.0 == name).expect("a story");
        now.is_in_backlog(story)
    };
    assert!(is_in_backlog("PAY-3"));
    let to_board = Action::move_story(key("PAY-3"), StatusId("1".into()));

    assert_eq!(t.act(to_board, true).await, done("Moved PAY-3 to To Do."));
    assert!(!is_in_backlog("PAY-3"));

    let back = t.undo().await;
    assert_eq!(back, done("Undone: moved PAY-3 to Backlog."));
    assert!(is_in_backlog("PAY-3"));
}

#[tokio::test(start_paused = true)]
async fn the_board_keeps_its_stories_while_the_backlog_is_missing() {
    let t = Kanban::with(Data::team_kanban()).await;
    for list in ["backlog", "issue"] {
        let path = format!("/rest/software/1.0/board/7/{list}");
        t.jira.edit(|data| {
            data.broken.clear();
            data.broken.insert(path, jira::Reply::text(500, ""));
        });

        t.engine.sync().await;

        t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);
        assert!(!t.now().problems.is_empty(), "{list}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_colleagues_story_asks_before_it_changes_lists() {
    let mut data = Data::team_kanban();
    let lena = serde_json::json!({"accountId": "lena-1", "displayName": "Lena"});
    data.set(3, "assignee", lena.clone());
    data.set(1, "assignee", lena);
    let t = Kanban::with(data).await;

    let there = t.act(set_sprint(&["PAY-3"], BOARD), false).await;

    assert_eq!(there, asks("PAY-3 is Lena's story. Move it anyway?"));
    let mine = t.act(set_sprint(&["PAY-4"], BOARD), false).await;
    assert_eq!(mine, done("Moved PAY-4 to the board."));
}

/// Then only the disk knows them, and the list has the number of no sprint.
#[tokio::test(start_paused = true)]
async fn after_a_start_the_board_keeps_its_stories_while_its_list_is_missing() {
    let t = Kanban::with(Data::team_kanban()).await;
    t.engine.saved().await;
    t.jira.edit(|data| {
        let path = "/rest/software/1.0/board/7/issue";
        data.broken.insert(path.into(), jira::Reply::text(500, ""));
    });
    let ports = Ports {
        jira: Arc::new(jira::cloud(&t.jira)),
        ..demo::ports(jiff::Timestamp::UNIX_EPOCH)
    };
    let store = open_store(&t.dir);
    let engine = Engine::with_pause(ports, store, false, Duration::ZERO);

    let t = Kanban { engine, ..t };
    t.engine.sync().await;

    t.assert_lists(&["PAY-1", "PAY-2"], &["PAY-3", "PAY-4"]);
    assert!(!t.now().problems.is_empty());
}
