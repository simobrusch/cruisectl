//! What decides about the state of a session, and how it ends.

use std::fs;
use std::time::{Duration, Instant};

use tokio::time::timeout;
use uuid::Uuid;

use super::support::*;
use crate::domain::{How, SessionState, Wants, Why};
use crate::engine::sessions::status::Patience;
use crate::engine::sessions::{MAX_SESSIONS, Told};
use crate::protocol::ToUi;
use crate::terminal::KeyName;

const LIMIT: Duration = Duration::from_secs(8);

fn waits(wants: Wants, text: &str) -> SessionState {
    SessionState::Waiting(Why {
        wants,
        text: text.into(),
    })
}

/// Short enough to see it in a test.
fn impatient() -> Patience {
    Patience {
        quiet: Duration::from_millis(200),
        stalled: Duration::from_millis(1200),
        ..Patience::default()
    }
}

#[tokio::test]
async fn the_process_decides_how_it_ended() {
    let world = World::new();
    let failed = |why: &str| SessionState::Failed(why.into());
    // Whatever it says about itself.
    let done = "printf '\\033]7501;state=done\\033\\\\\\033]7501;state=error\\033\\\\'";
    for (script, expected) in [
        ("exit 0", SessionState::Finished),
        ("exit 3", failed("It ended with code 3.")),
        ("kill -9 $$", failed("Signal 9 ended it.")),
        (
            "printf '\\033]7501;state=error\\033\\\\'; exit 0",
            SessionState::Finished,
        ),
    ] {
        let mut session = world.start(script).await;
        assert_eq!(session.end().await.state, expected, "{script}");
    }
    let mut session = world.start(&format!("{done}; read -r x")).await;
    let turn = waits(Wants::Turn, "");
    session.until(|state| *state == turn).await;
}

#[tokio::test]
async fn a_report_decides_until_the_user_types() {
    let world = World::new();
    let script = "printf '\\033]7501;state=blocked:kind=permission:msg=TWF5IEk/\\033\\\\'; read -r x; \
        sleep 0.5; printf '\\033]7501;state=working\\033\\\\'; read -r x";
    let mut session = world.start(script).await;
    let looker = world.look_at(&session, SIZE);
    let asks = waits(Wants::Permission, "May I?");
    session.until(|state| *state == asks).await;

    looker.press(KeyName::Enter).await;

    let runs = |state: &SessionState| matches!(state, SessionState::Running { .. });
    session.until(runs).await;
    session.until(|state| *state == SessionState::Working).await;
}

#[tokio::test]
async fn a_silent_program_is_quiet_and_an_agent_stalls() {
    let world = World::with_patience(impatient());
    // The clock and the sign change all the time, but say nothing.
    let script =
        "echo 'Building'; i=0; while :; do i=$((i+1)); printf \"\\r* $i s\"; sleep 0.1; done";
    let mut busy = world.start(script).await;
    let mut quiet = world
        .start("echo one; read -r x; echo two; read -r x")
        .await;
    let looker = world.look_at(&quiet, SIZE);

    let is_quiet = |state: &SessionState| {
        matches!(
            state,
            SessionState::Running {
                quiet_since: Some(_)
            }
        )
    };
    quiet.until(is_quiet).await;
    quiet.until(|state| *state == SessionState::Stalled).await;
    busy.until(|state| *state == SessionState::Stalled).await;

    looker.press(KeyName::Enter).await;
    let runs = |state: &SessionState| matches!(state, SessionState::Running { .. });
    quiet.until(runs).await;
}

#[tokio::test]
async fn a_changed_file_shows_that_an_agent_gets_on() {
    let world = World::with_patience(impatient());
    let script = "while [ ! -e stop ]; do date > file; sleep 0.1; done; sleep 60";
    let mut session = world.start(script).await;

    let is_stalled = |told: &Told| told.state == SessionState::Stalled;
    let stalled = session.news.wait_for(is_stalled);
    let has_stalled = timeout(impatient().stalled * 3, stalled).await.is_ok();
    assert!(!has_stalled, "it changes a file all the time");

    fs::write(world.folder.path().join("stop"), "").expect("write");
    session.until(|state| *state == SessionState::Stalled).await;
}

#[tokio::test]
async fn an_agent_with_too_many_files_says_that_nobody_can_watch_it() {
    let world = World::with_patience(Patience {
        files: 1,
        ..impatient()
    });
    fs::write(world.folder.path().join("one"), "").expect("write");
    fs::write(world.folder.path().join("two"), "").expect("write");
    let mut session = world
        .start("echo Building; read -r x; echo on; read -r x")
        .await;
    let looker = world.look_at(&session, SIZE);

    let is_noted = |told: &Told| told.unwatched_since.is_some();
    let noted = session.news.wait_for(is_noted);
    let told = timeout(PATIENCE, noted).await.expect("in time");
    let told = told.expect("should go on").clone();
    assert_ne!(told.state, SessionState::Stalled);

    looker.press(KeyName::Enter).await;
    let watched = session.news.wait_for(|told| told.unwatched_since.is_none());
    assert!(timeout(PATIENCE, watched).await.is_ok());
}

#[tokio::test]
async fn stopping_ends_the_program_and_its_children() {
    let world = World::new();
    let script = "sleep 1000 & echo $! > child; echo ready; wait";
    let mut session = world.start(script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("ready").await;

    world.terminals.stop(session.id).expect("should stop");

    let told = session.end().await;
    assert_eq!(told.state, SessionState::Ended(How::Stopped));
    looker.until_ended().await;
    let child = fs::read_to_string(world.folder.path().join("child")).expect("a child");
    let process = format!("/proc/{}", child.trim());
    assert!(!fs::exists(process).expect("Linux"));
    assert_eq!(
        world.terminals.stop(session.id),
        Err("This session has ended.")
    );
}

#[tokio::test]
async fn an_ended_session_still_shows_its_last_view() {
    let world = World::new();
    let mut session = world.start("echo the last words; exit 1").await;
    session.end().await;

    let mut looker = world.look_at(&session, SIZE);
    looker.until("the last words").await;

    let message = looker.next().await;
    assert!(matches!(message, ToUi::SessionEnded { .. }), "{message:?}");
    let input = crate::protocol::Input::Focus(true);
    assert_eq!(looker.send(input).await, Err("This session has ended."));
    let unknown = Looker::new(&world, Uuid::nil());
    let opened = world.terminals.open(Uuid::nil(), unknown.client, SIZE);
    assert_eq!(opened, Err("This session is not there any more."));
}

#[tokio::test]
async fn a_crash_of_ours_ends_only_that_session() {
    let world = World::new();
    let mut session = world.start("sleep 1000").await;
    let other = world.start("read -r x; echo well").await;
    let mut looker = world.look_at(&session, SIZE);
    let mut healthy = world.look_at(&other, SIZE);
    looker.next().await;

    world.terminals.crash(session.id);

    let SessionState::Failed(why) = session.end().await.state else {
        panic!("it should have failed");
    };
    assert!(why.contains("Please report this"), "{why}");
    looker.until_ended().await;
    healthy.enter("").await;
    healthy.until("well").await;
}

#[tokio::test]
async fn only_so_many_sessions_run_at_once() {
    let world = World::new();
    let mut sessions = Vec::new();
    for _ in 0..MAX_SESSIONS {
        sessions.push(world.start("sleep 1000").await);
    }

    let refused = world.try_start("true").await.err();
    let expected = "32 sessions are running already. End one of them first.";
    assert_eq!(refused.as_deref(), Some(expected));

    world.terminals.stop(sessions[0].id).expect("should stop");
    sessions[0].end().await;
    world.start("sleep 1000").await;
}

#[tokio::test]
async fn the_end_of_all_waits_for_those_that_start_and_lets_none_begin() {
    let world = World::new();
    let start = Instant::now();
    let mut sessions = Vec::new();
    for _ in 0..3 {
        sessions.push(
            world
                .start("trap '' HUP TERM; while :; do sleep 1; done")
                .await,
        );
    }
    let starting = world.try_start("sleep 1000");

    let (late, left) = tokio::join!(starting, world.terminals.end_all(LIMIT));

    assert!(left.is_empty(), "{left:?}");
    assert!(start.elapsed() < LIMIT, "{:?}", start.elapsed());
    for session in sessions.iter_mut().chain(&mut late.ok()) {
        let state = session.news.borrow().state.clone();
        assert_eq!(state, SessionState::Ended(How::EngineStopped));
    }
    let refused = world.try_start("true").await.err();
    let expected = "The engine is stopping, so no session starts any more.";
    assert_eq!(refused.as_deref(), Some(expected));
}

#[tokio::test]
async fn a_program_that_cannot_start_says_why() {
    let world = World::new();
    let mut launch = launch("true", world.folder.path());
    launch.program = "/no/such/program".into();
    let start = crate::engine::sessions::begin::Start {
        id: Uuid::new_v4(),
        is_agent: true,
        launch,
        size: SIZE,
        colors: crate::terminal::Colors::default(),
    };

    let refused = world.terminals.start(start).await.expect_err("no program");

    assert!(refused.contains("/no/such/program"), "{refused}");
    // It has not taken a place.
    world.start("true").await;
}
