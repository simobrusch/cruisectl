//! What the engine keeps about its sessions, also after its end.

use std::fs;
use std::time::Duration;

use tempfile::TempDir;
use uuid::Uuid;

use super::support::{PATIENCE, SIZE, launch};
use crate::ai::tests::fake::wait_until;
use crate::domain::{Actor, How, LogEntry, Session, SessionState, Snapshot, StoryKey};
use crate::engine::Engine;
use crate::engine::sessions::begin::left_note;
use crate::engine::sessions::running::NewSession;
use crate::family::fake::{Started, process};
use crate::ports::not_connected;
use crate::pty::Leftover;
use crate::store::{Program, Store};

pub struct World {
    pub dir: TempDir,
}

impl World {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        Self { dir }
    }

    /// The next one on the same database. The last one has to be closed.
    pub fn engine(&self) -> Engine {
        let store = Store::open(&self.dir.path().join("test.db")).expect("store");
        Engine::new(not_connected(), store, false)
    }

    pub fn agent(&self, script: &str) -> NewSession {
        let program = Program::Agent {
            agent: "claude".into(),
            story: StoryKey("PAY-1".into()),
            repo: "shop/pay".into(),
        };
        NewSession {
            conversation: Some("a1".into()),
            is_fake: true,
            ..NewSession::new(program, launch(script, self.dir.path()), SIZE)
        }
    }

    /// Every file that the engine wrote.
    fn stored(&self) -> String {
        let files = fs::read_dir(self.dir.path()).expect("folder");
        files
            .map(|file| fs::read(file.expect("entry").path()).unwrap_or_default())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .collect()
    }
}

pub async fn until(engine: &Engine, fits: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let mut updates = engine.subscribe();
    let waiting = updates.wait_for(|snapshot| fits(snapshot));
    let snapshot = tokio::time::timeout(PATIENCE, waiting).await;
    (**snapshot.expect("in time").expect("an engine")).clone()
}

pub fn one(snapshot: &Snapshot, id: Uuid) -> Option<&Session> {
    snapshot.sessions.iter().find(|session| session.id == id)
}

/// What the log says, oldest first.
fn log(snapshot: &Snapshot) -> Vec<(Actor, &str, &str)> {
    let line = |entry: &'_ LogEntry| entry.target.as_deref() == Some("PAY-1");
    let lines = snapshot.log.iter().rev();
    assert!(snapshot.log.iter().all(line), "each names the story");
    lines
        .map(|entry| (entry.actor.clone(), &*entry.what, &*entry.result))
        .collect()
}

pub async fn close(engine: &Engine) {
    engine.end_sessions(PATIENCE).await;
    engine.give_up_running();
    engine.saved().await;
}

#[tokio::test]
async fn the_log_has_the_start_and_the_end_but_never_the_contents() {
    let world = World::new();
    let engine = world.engine();
    let claude = || Actor::Agent("claude".into());
    let script = "echo secret-output; \
        printf '\\033]7501;state=blocked:kind=permission:msg=c2VjcmV0LXJlcG9ydA==\\033\\\\'; read -r x; exit 2";

    let id = engine
        .start_session(world.agent(script))
        .await
        .expect("starts");
    let asks = |s: &Snapshot| matches!(&one(s, id).expect("there").state, SessionState::Waiting(why) if why.text == "secret-report");
    until(&engine, asks).await;
    // All sessions are saved again when another one starts.
    let failing = engine
        .start_session(world.agent("exit 2"))
        .await
        .expect("starts");
    until(&engine, |s| one(s, failing).expect("there").state.is_over()).await;
    engine.saved().await;
    let stored = world.stored();
    assert!(stored.contains("Permission"), "the database was read");
    assert!(!stored.contains("secret-"));
    engine.terminals().stop(id).expect("should stop");
    let over = |s: &Snapshot| one(s, id).expect("there").state.is_over();
    let snapshot = until(&engine, over).await;

    let expected = [
        (Actor::Me, "start claude", "Started."),
        (Actor::Me, "start claude", "Started."),
        (claude(), "end claude", "Failed: It ended with code 2."),
        (Actor::Me, "stop claude", "Stopped."),
    ];
    assert_eq!(log(&snapshot), expected);
    close(&engine).await;
    let stored = world.stored();
    assert!(stored.contains("start claude"), "the database was read");
    assert!(!stored.contains("secret-"));
}

#[tokio::test]
async fn sessions_end_with_the_engine_and_can_be_resumed_once() {
    let world = World::new();
    let engine = world.engine();
    let id = engine
        .start_session(world.agent("sleep 1000"))
        .await
        .expect("starts");
    assert_eq!(engine.busy_sessions(), 1);
    assert!(
        !one(&engine.subscribe().borrow(), id)
            .expect("there")
            .can_resume
    );

    close(&engine).await;
    drop(engine);
    let engine = world.engine();
    let snapshot = (**engine.subscribe().borrow()).clone();

    let ended = one(&snapshot, id).expect("still there");
    assert_eq!(ended.state, SessionState::Ended(How::EngineStopped));
    assert!(ended.can_resume);
    assert_eq!(engine.busy_sessions(), 0, "nothing starts by itself");
    let expected = (Actor::Engine, "stop claude", "Stopped with the engine.");
    assert_eq!(log(&snapshot).last(), Some(&expected));

    let resume = || NewSession {
        resumes: Some(id),
        ..world.agent("sleep 1000")
    };
    let mut broken = resume();
    broken.launch.program = "/no/such/program".into();
    assert!(engine.start_session(broken).await.is_err());
    // Two at the same time must not go on with one conversation.
    let both = tokio::join!(
        engine.start_session(resume()),
        engine.start_session(resume())
    );
    let new = match both {
        (Ok(new), Err(why)) | (Err(why), Ok(new)) => {
            assert_eq!(why, "This session can't be resumed.");
            new
        }
        other => panic!("one of them should start: {other:?}"),
    };
    assert_ne!(new, id);
    let snapshot = (**engine.subscribe().borrow()).clone();
    assert!(!one(&snapshot, id).expect("there").can_resume);
    let expected = (Actor::Me, "resume claude", "Started.");
    assert_eq!(log(&snapshot).last(), Some(&expected));
    let again = engine.start_session(resume()).await;
    assert_eq!(again, Err("This session can't be resumed.".into()));
    close(&engine).await;
}

#[tokio::test]
async fn after_a_crash_the_sessions_have_ended_and_nothing_starts() {
    let world = World::new();
    let engine = world.engine();
    let id = engine
        .start_session(world.agent("sleep 1000"))
        .await
        .expect("starts");
    engine.saved().await;

    // As if this engine was gone without a goodbye.
    let next = world.engine();

    let snapshot = (**next.subscribe().borrow()).clone();
    let ended = one(&snapshot, id).expect("still there");
    assert_eq!(ended.state, SessionState::Ended(How::EngineLost));
    assert!(ended.can_resume);
    assert_eq!(next.busy_sessions(), 0);
    let lines = log(&snapshot);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!((&lines[1].0, lines[1].1), (&Actor::Engine, "stop claude"));
    close(&engine).await;
}

#[tokio::test]
async fn what_could_not_be_ended_is_named_also_after_a_restart() {
    let world = World::new();
    let engine = world.engine();
    let started = engine.start_session(world.agent("sleep 1000")).await;
    let id = started.expect("starts");
    let note = "Could not end sleep (12). It may still run.";

    // As if it could not be ended.
    engine.change(|state| state.end_sessions(&[(id, note.into())]));
    engine.saved().await;

    for engine in [&engine, &world.engine()] {
        let snapshot = (**engine.subscribe().borrow()).clone();
        let session = one(&snapshot, id).expect("there");
        assert_eq!(session.state, SessionState::Ended(How::EngineStopped));
        assert_eq!(session.notes, [note]);
    }
    close(&engine).await;
}

#[tokio::test]
async fn an_agent_never_starts_without_a_sandbox() {
    let world = World::new();
    let engine = world.engine();
    let real = NewSession {
        is_fake: false,
        ..world.agent("true")
    };

    let refused = engine.start_session(real).await;

    let expected = "An agent only starts in a sandbox. Please report this.";
    assert_eq!(refused, Err(expected.into()));
    assert!(engine.subscribe().borrow().sessions.is_empty());
}

/// A program can choose the name of its process.
#[test]
fn the_name_of_what_is_left_cannot_control_anything() {
    let one = Leftover {
        id: 12,
        name: "a\nb\x1b[31m".into(),
    };

    let expected = "Could not end a b[31m (12). It may still run.";
    assert_eq!(left_note(&[one]), expected);
}

/// It ignores that its terminal is closed, and on a busy computer the search for its
/// children takes too long.
#[tokio::test]
async fn no_program_outlives_the_engine_on_a_busy_computer() {
    let world = World::new();
    let engine = world.engine();
    let hold = engine.terminals().hold_searches();
    let script = "trap '' HUP; sleep 1000 & echo \"$$ $!\" >ids; wait";
    let started = engine.start_session(world.agent(script)).await;
    started.expect("starts");
    let read = || fs::read_to_string(world.dir.path().join("ids")).unwrap_or_default();
    wait_until(|| read().ends_with('\n')).await;
    let all = Started(read().split_whitespace().map(process).collect());
    let _release = hold();

    engine.end_sessions(Duration::from_secs(2)).await;

    wait_until(|| all.is_gone()).await;
}
