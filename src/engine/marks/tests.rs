use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tempfile::TempDir;
use tokio::time::sleep;

use super::*;
use crate::demo;
use crate::domain::fixtures::{at, story};
use crate::domain::samples;
use crate::domain::{
    AiRequest, Block, Readiness, ReadyRecord, Status, StoryAnswer, StoryMark, StoryRequest,
};
use crate::engine::Desk;
use crate::engine::state::NO_BOARD;
use crate::engine::works::Book as _;
use crate::paths::{Folders, Paths, Profile};
use crate::ports::{
    AccountNow, Ask, Fetched, Jira, JiraData, PortError, Ports, RankMove, Refusal, SprintMove,
    StatusMove, Unplanned,
};
use crate::store::Store;
use crate::story_draft::DraftStore;

/// Jira with one story, whose text and time can change.
struct OneStory(Mutex<StoryDetails>);

fn refuse<T, E: From<PortError>>() -> Result<T, E> {
    Err(PortError::Offline.into())
}

impl OneStory {
    fn now(&self) -> StoryDetails {
        self.0.lock().expect("no panic").clone()
    }

    fn change(&self, change: impl FnOnce(&mut StoryDetails)) {
        change(&mut self.0.lock().expect("no panic"));
    }
}

#[async_trait]
impl Jira for OneStory {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        let story = Story {
            updated: self.now().updated,
            ..story("PAY-1")
        };
        Ok(Fetched {
            data: Some(JiraData {
                stories: vec![story],
                ..NO_BOARD
            }),
            missing: Vec::new(),
            cut: Vec::new(),
            problems: Vec::new(),
        })
    }

    async fn details(&self, _: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        Ok(self.now())
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        refuse()
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        refuse()
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        refuse()
    }
}

struct Board {
    jira: Arc<OneStory>,
    engine: Engine,
    folder: TempDir,
}

fn key() -> StoryKey {
    StoryKey("PAY-1".into())
}

fn whole(updated: i64) -> StoryDetails {
    StoryDetails {
        comments_problem: None,
        updated: Some(at(updated)),
        ..samples::details()
    }
}

fn open(folder: &TempDir) -> Store {
    Store::open(&folder.path().join("test.db")).expect("store")
}

async fn keep_drafts(engine: &Engine, folder: &TempDir) {
    let name = |name: &str| folder.path().join(name);
    let folders = Folders {
        config: name("config"),
        data: name("data"),
        runtime: None,
        temp: name("temp"),
    };
    let paths = Paths::in_folders(&folders, 501, &Profile::demo());
    let desk = Desk::new(DraftStore::new(&paths), None);
    engine.keep_drafts(desk).await;
}

/// What an agent said about this state of the story.
fn answer(story: &StoryDetails) -> SavedReady {
    let ready = Readiness::Ready.into();
    let print = Fingerprint::of_details(story);
    let record = ReadyRecord::by_agent(print, "Codex".into(), ready, Vec::new(), at(100));
    SavedReady {
        site: String::new(),
        story: key(),
        record: record.with_updated(story.updated),
    }
}

impl Board {
    /// With this answer from before, if there is one.
    async fn new(story: StoryDetails, known: Option<&SavedReady>) -> Self {
        let folder = tempfile::tempdir().expect("temp dir");
        let mut store = open(&folder);
        if let Some(known) = known {
            store.save_ready(known).expect("save");
        }
        let jira = Arc::new(OneStory(Mutex::new(story)));
        let ports = Ports {
            jira: jira.clone(),
            ..demo::ports(Timestamp::UNIX_EPOCH)
        };
        let engine = Engine::new(ports, store, true);
        engine.sync().await;
        keep_drafts(&engine, &folder).await;
        Self {
            jira,
            engine,
            folder,
        }
    }

    fn story(&self) -> Story {
        self.engine.subscribe().borrow().stories[0].clone()
    }

    fn mark(&self) -> Option<StoryMark> {
        self.story().mark.map(|mark| *mark)
    }

    fn holds(&self) -> Option<Holds> {
        self.mark().map(|mark| mark.holds)
    }

    async fn read(&self) {
        self.engine.details(key(), None).await.expect("a story");
    }

    fn saved_time(&self) -> Option<Timestamp> {
        let record = open(&self.folder).ready_record("", &key()).expect("read");
        record.and_then(|record| record.updated)
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_from_before_is_on_the_board() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;

    assert_eq!(board.story().readiness, Readiness::Ready);
    let mark = board.mark().expect("a mark");
    assert_eq!(mark.by, ReadyBy::Agent("Codex".into()));
    assert_eq!((mark.holds, mark.at), (Holds::Yes, at(100)));
}

#[tokio::test(start_paused = true)]
async fn a_story_that_nobody_checked_has_no_mark() {
    let board = Board::new(whole(10), None).await;

    assert_eq!(board.story().readiness, Readiness::Unknown);
    assert_eq!(board.mark(), None);
    board.read().await;
    assert_eq!(board.mark(), None);
}

#[tokio::test(start_paused = true)]
async fn after_a_change_nothing_is_ready_until_somebody_reads_the_same_text() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;
    // Somebody moved it, for example.
    board.jira.change(|story| story.updated = Some(at(20)));
    board.engine.sync().await;
    assert_eq!(board.story().readiness, Readiness::Unknown);
    assert_eq!(board.holds(), Some(Holds::Changed));

    board.read().await;

    assert_eq!(board.story().readiness, Readiness::Ready);
    assert_eq!(board.holds(), Some(Holds::Yes));
    for _ in 0..200 {
        if board.saved_time() == Some(at(20)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        sleep(Duration::from_millis(5)).await;
    }
    panic!("the new time is saved, so that the next start knows it");
}

#[tokio::test(start_paused = true)]
async fn another_text_is_no_answer_whatever_the_times_say() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;
    // As if it came while the story was read for the answer.
    board
        .jira
        .change(|story| story.description = Vec::<Block>::new());

    board.read().await;
    assert_eq!(board.story().readiness, Readiness::Unknown);
    assert_eq!(board.holds(), Some(Holds::Changed));

    board.jira.change(|now| *now = story);
    board.read().await;
    assert_eq!(board.holds(), Some(Holds::Yes));
}

#[tokio::test(start_paused = true)]
async fn without_the_comments_nobody_learns_anything_about_an_agents_answer() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;
    board.jira.change(|story| {
        story.updated = Some(at(20));
        story.comments_problem = Some("No answer.".into());
    });
    board.engine.sync().await;

    board.read().await;

    assert_eq!(board.holds(), Some(Holds::Changed));
}

#[tokio::test(start_paused = true)]
async fn an_answer_without_a_time_is_in_doubt_until_somebody_reads_the_story() {
    let story = whole(10);
    let mut old = answer(&story);
    old.record.updated = None;
    let board = Board::new(story, Some(&old)).await;
    assert_eq!(board.story().readiness, Readiness::Unknown);
    assert_eq!(board.holds(), Some(Holds::Unsure));

    board.read().await;

    assert_eq!(board.story().readiness, Readiness::Ready);
}

#[tokio::test(start_paused = true)]
async fn what_a_work_finds_out_is_on_the_board_at_once() {
    let story = whole(10);
    let board = Board::new(story.clone(), None).await;

    let saved = board.engine.book().save_ready(answer(&story)).await;

    saved.expect("save");
    assert_eq!(board.story().readiness, Readiness::Ready);
}

#[tokio::test(start_paused = true)]
async fn a_newer_answer_is_not_replaced_by_an_old_one_with_a_new_time() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;
    let mut newer = answer(&story);
    newer.record = ReadyRecord::by_me(newer.record.story, Readiness::Ready, at(200));
    let mut renewed = answer(&story);
    renewed.record.updated = Some(at(20));
    let book = board.engine.book();
    book.save_ready(newer.clone()).await.expect("save");

    let done = book.renew_ready(answer(&story), renewed).await;

    done.expect("save");
    let kept = open(&board.folder).ready_record("", &key()).expect("read");
    assert_eq!(kept, Some(newer.record));
}

/// The story changed while somebody still looked at the older text.
#[tokio::test(start_paused = true)]
async fn an_answer_about_an_older_text_replaces_nothing() {
    let old = whole(10);
    let board = Board::new(old.clone(), Some(&answer(&old))).await;
    let now = StoryDetails {
        description: Vec::new(),
        ..whole(20)
    };
    let book = board.engine.book();
    book.save_ready(answer(&now)).await.expect("save");
    let mut late = answer(&old);
    late.record.at = at(300);

    let told = book.keep_ready(late.clone(), Some(answer(&old).record));

    assert_eq!(told.await.expect("save"), late.record);
    let kept = open(&board.folder).ready_record("", &key()).expect("read");
    assert_eq!(kept, Some(answer(&now).record));
}

/// The same key means another story there.
#[test]
fn an_answer_about_another_site_is_no_mark() {
    let mut marks = Marks::default();
    let known = SavedReady {
        site: "Shop.example".into(),
        ..answer(&whole(10))
    };
    marks.learn(known);
    let mut stories = [Story {
        updated: Some(at(10)),
        ..story("PAY-1")
    }];

    marks.show("other.example", &mut stories);
    assert_eq!(stories[0].mark, None);
    assert_eq!(marks.look("other.example", &whole(11)), Look::default());

    marks.show("shop.example", &mut stories);
    assert!(stories[0].mark.is_some());
}

#[test]
fn without_an_account_nobody_knows_whose_stories_these_are() {
    let folder = tempfile::tempdir().expect("temp dir");
    let mut store = open(&folder);
    store.save_ready(&answer(&whole(10))).expect("save");
    let state = State::load(store, false, &AccountNow::Unknown);
    let mut stories = [story("PAY-1")];

    state.show_marks(&mut stories);

    assert_eq!(stories[0].mark, None);
}

/// Another account of the same site can see other parts of a story.
#[tokio::test(start_paused = true)]
async fn what_an_earlier_login_read_says_nothing() {
    let story = whole(10);
    let board = Board::new(story.clone(), Some(&answer(&story))).await;
    let other = StoryDetails {
        description: Vec::new(),
        ..whole(20)
    };
    let login = *board.engine.logins().borrow();

    board.engine.compare_mark(login + 1, &other);
    assert_eq!(board.holds(), Some(Holds::Yes));

    board.engine.compare_mark(login, &other);
    assert_eq!(board.holds(), Some(Holds::Changed));
}

#[tokio::test(start_paused = true)]
async fn a_story_without_its_comments_is_not_checked() {
    let board = Board::new(whole(10), None).await;
    board
        .jira
        .change(|story| story.comments_problem = Some("No answer.".into()));
    let check = AiRequest::Check {
        id: uuid::Uuid::from_u128(1),
        story: key(),
        agreed: None,
    };

    let answer = board.engine.new_story(None, StoryRequest::Ai(check)).await;

    let StoryAnswer::Failed(why) = answer else {
        panic!("a failure, not {answer:?}");
    };
    assert!(why.contains("couldn't be read"), "{why}");
    assert_eq!(board.mark(), None);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_can_not_be_saved_counts_until_the_engine_ends() {
    let board = Board::new(whole(10), None).await;
    let file = rusqlite::Connection::open(board.folder.path().join("test.db"));
    let is_full = "CREATE TRIGGER is_full BEFORE INSERT ON ready
                   BEGIN SELECT RAISE(ABORT, 'full'); END";
    file.expect("open").execute_batch(is_full).expect("trigger");
    let word = StoryRequest::SayReady {
        key: key(),
        is_ready: true,
    };

    let answer = board.engine.new_story(None, word).await;

    let StoryAnswer::Done(text) = answer else {
        panic!("a result, not {answer:?}");
    };
    assert!(text.contains("couldn't be saved"), "{text}");
    assert_eq!(board.story().readiness, Readiness::Ready);
}

#[tokio::test(start_paused = true)]
async fn without_an_account_nobody_can_call_a_story_ready() {
    let ports = Ports {
        jira: Arc::new(OneStory(Mutex::new(whole(10)))),
        ..demo::ports(Timestamp::UNIX_EPOCH)
    };
    let folder = tempfile::tempdir().expect("temp dir");
    let engine = Engine::new(ports, open(&folder), false);
    keep_drafts(&engine, &folder).await;
    let word = StoryRequest::SayReady {
        key: key(),
        is_ready: true,
    };

    let answer = engine.new_story(None, word).await;

    let StoryAnswer::Failed(why) = answer else {
        panic!("a failure, not {answer:?}");
    };
    assert!(why.contains("whose stories"), "{why}");
}
