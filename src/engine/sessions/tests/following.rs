//! How the engine takes over what its sessions tell. The programs are only played,
//! so the clock can be too.

use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use super::kept::{World, one};
use crate::domain::{How, SessionState, StoryKey};
use crate::engine::Engine;
use crate::engine::sessions::Told;
use crate::store::{Program, SavedSession, Store};

fn saved(program: Program, state: SessionState) -> SavedSession {
    SavedSession {
        id: Uuid::new_v4(),
        account: None,
        program,
        folder: "/home/alex/pay".into(),
        conversation: None,
        state,
        since: Timestamp::UNIX_EPOCH,
        notes: Vec::new(),
    }
}

fn agent() -> Program {
    Program::Agent {
        agent: "claude".into(),
        story: StoryKey("PAY-1".into()),
        repo: "shop/pay".into(),
    }
}

fn play(engine: &Engine) -> (Uuid, watch::Sender<Told>) {
    let session = saved(agent(), SessionState::Working);
    (session.id, engine.pretend(session))
}

fn turn(told: &watch::Sender<Told>, state: SessionState) {
    told.send_modify(|told| told.state = state);
}

/// What the snapshot says about it.
fn state(engine: &Engine, id: Uuid) -> SessionState {
    let snapshot = engine.subscribe().borrow().clone();
    one(&snapshot, id).expect("there").state.clone()
}

/// Lets the tasks work without letting time pass.
async fn soon() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

const QUIET: SessionState = SessionState::Running { quiet_since: None };

#[tokio::test(start_paused = true)]
async fn the_first_news_and_an_end_come_at_once() {
    let world = World::new();
    let engine = world.engine();
    let (id, told) = play(&engine);
    let start = Instant::now();
    soon().await;

    turn(&told, QUIET);
    soon().await;
    turn(&told, SessionState::Finished);
    soon().await;

    assert_eq!(state(&engine, id), SessionState::Finished);
    assert_eq!(start.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn all_sessions_share_the_pause_between_two_snapshots() {
    let world = World::new();
    let engine = world.engine();
    let all: Vec<_> = (0..10).map(|_| play(&engine)).collect();
    sleep(Duration::from_secs(1)).await;
    let before = engine.subscribe().borrow().revision;

    let start = Instant::now();
    for number in 0..100 {
        let state = [QUIET, SessionState::Working][number % 2].clone();
        for (_, told) in &all {
            turn(told, state.clone());
        }
        sleep(Duration::from_millis(10)).await;
    }
    let snapshots = engine.subscribe().borrow().revision - before;

    assert_eq!(start.elapsed(), Duration::from_secs(1));
    assert!((5..=6).contains(&snapshots), "{snapshots} in a second");
    for (_, told) in &all {
        turn(told, SessionState::Stalled);
    }
    sleep(Duration::from_millis(200)).await;
    for (id, _) in &all {
        assert_eq!(state(&engine, *id), SessionState::Stalled);
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_nobody_can_watch_has_a_note_until_something_new_comes() {
    let world = World::new();
    let engine = world.engine();
    let (id, told) = play(&engine);
    let notes = || {
        let snapshot = engine.subscribe().borrow().clone();
        one(&snapshot, id).expect("there").notes.clone()
    };

    told.send_modify(|told| told.unwatched_since = Some(Timestamp::now()));
    sleep(Duration::from_secs(1)).await;
    let start = "Too many files to watch, no output since ";
    assert!(notes()[0].starts_with(start), "{:?}", notes());
    assert_eq!(state(&engine, id), SessionState::Working);

    told.send_modify(|told| told.unwatched_since = None);
    sleep(Duration::from_secs(1)).await;
    assert!(notes().is_empty(), "{:?}", notes());

    told.send_modify(|told| told.unwatched_since = Some(Timestamp::now()));
    engine.change(|state| state.end_sessions(&[]));
    assert!(notes().is_empty(), "nobody needs to watch it any more");
}

#[tokio::test(start_paused = true)]
async fn only_so_many_ended_sessions_stay() {
    let world = World::new();
    let engine = world.engine();
    let running = play(&engine);
    let mut senders = Vec::new();
    for (program, count) in [(agent(), 105), (Program::Shell, 25)] {
        for number in 0..count {
            let session = SavedSession {
                notes: vec![number.to_string()],
                ..saved(program.clone(), SessionState::Ended(How::Stopped))
            };
            senders.push(engine.pretend(session));
        }
    }
    soon().await;
    engine.saved().await;

    let snapshot = engine.subscribe().borrow().clone();
    assert_eq!(snapshot.sessions.len(), 101, "and the one that runs");
    assert!(one(&snapshot, running.0).is_some());
    assert_eq!(snapshot.sessions[1].notes, ["5"], "the oldest go");
    assert_eq!(snapshot.shells.len(), 20);
    assert_eq!(snapshot.shells[0].notes, ["5"]);
    let store = Store::open(&world.dir.path().join("test.db")).expect("store");
    let sessions = store.load_sessions().expect("load").items;
    assert_eq!(sessions.len(), 121);
}
