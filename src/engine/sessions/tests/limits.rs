//! What keeps a program or a client from taking too much, and from staying when it
//! should be gone.

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::time::{Instant, timeout};
use uuid::Uuid;

use super::support::*;
use crate::engine::sessions::Told;
use crate::engine::sessions::begin::{Start, blocked_note};
use crate::protocol::ToUi;
use crate::pty::network_tests::{HOST, ask};
use crate::pty::tests::fake::{Fake, has_sandbox};
use crate::terminal::Colors;

#[tokio::test]
async fn a_program_is_shown_at_most_every_8_ms() {
    let world = World::new();
    // Many small pieces, as a large one takes longer than the pause.
    let script = "i=0; while :; do i=$((i+1)); echo $i; done";
    let session = world.start(script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("1").await;

    let start = Instant::now();
    let mut views = 0;
    while start.elapsed() < Duration::from_secs(1) {
        if matches!(looker.next().await, ToUi::View { .. }) {
            views += 1;
        }
    }

    // One more waited already, and one can come at the very end.
    let most = start.elapsed().as_millis() / 8 + 2;
    assert!(views <= most, "{views} views instead of {most}");
}

#[tokio::test]
async fn only_so_many_last_views_stay() {
    let world = World::new();
    let mut sessions = Vec::new();
    for number in 0..33 {
        let mut session = world.start(&format!("echo number {number}")).await;
        session.end().await;
        sessions.push(session);
    }

    let mut looker = world.look_at(&sessions[1], SIZE);
    looker.until("number 1").await;
    let late = Looker::new(&world, sessions[0].id);
    let opened = world.terminals.open(sessions[0].id, late.client, SIZE);
    assert_eq!(opened, Err("This session is not there any more."));
}

#[tokio::test]
async fn the_user_hears_which_login_an_agent_did_not_get() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let mut launch = fake.launch("true", fake.agent());
    let proxy = "http://user:made-up@proxy.example";
    launch.env.push(("HTTPS_PROXY".into(), proxy.into()));
    let start = Start {
        id: Uuid::new_v4(),
        is_agent: true,
        launch,
        size: SIZE,
        colors: Colors::default(),
    };

    let news = World::new().terminals.start(start).await.expect("starts");

    let notes = news.borrow().notes.clone();
    let expected =
        "The agent doesn't use your proxy in HTTPS_PROXY, so it may not reach its service.";
    assert_eq!(notes, [expected]);
}

/// Otherwise a missing package looks like a mistake of the agent. It is said at once, and
/// it stays after the end.
#[tokio::test]
async fn the_user_hears_what_an_agent_wanted_to_reach() {
    if !has_sandbox() {
        return;
    }
    let fake = Fake::new();
    let go = fake.folder.join("go");
    let script = format!(
        "{}; while test ! -e go; do sleep 0.05; done; {}",
        ask("evil.example", "evil.example"),
        ask("other.example", "other.example")
    );
    let mut launch = fake.launch(&script, fake.agent_with(&[HOST], None));
    launch.program = "/bin/bash".into();
    let start = Start {
        id: Uuid::new_v4(),
        is_agent: true,
        launch,
        size: SIZE,
        colors: Colors::default(),
    };
    let world = World::new();
    let mut news = world.terminals.start(start).await.expect("starts");

    let said = "It could not reach everything: evil.example isn't on the list of allowed hosts.";
    let is_said = |told: &Told| told.notes == [said];
    let waiting = timeout(Duration::from_secs(20), news.wait_for(is_said)).await;
    drop(waiting.expect("it is said").expect("it still runs"));
    fs::write(go, "").expect("write");

    let told = news.wait_for(|told| told.state.is_over()).await;
    let notes = told.expect("an end").notes.clone();
    let both = "It could not reach everything: evil.example isn't on the list of allowed hosts, \
                other.example isn't on the list of allowed hosts.";
    assert_eq!(notes, [both]);
}

#[test]
fn a_program_with_many_wishes_gets_a_short_note() {
    let blocked = |count: usize| {
        let all: Vec<_> = (1..=count).map(|x| format!("host {x}")).collect();
        blocked_note(&all)
    };
    assert_eq!(blocked(0), None);
    let three = "It could not reach everything: host 1, host 2, host 3.";
    assert_eq!(blocked(3).as_deref(), Some(three));
    let more = "It could not reach everything: host 1, host 2, host 3, 7 more.";
    assert_eq!(blocked(10).as_deref(), Some(more));
}

/// The engine stops while the program is on its way.
#[tokio::test]
async fn a_program_that_starts_too_late_is_ended() {
    let world = World::new();
    let folder = world.folder.path();
    let (release, blocked) = mpsc::channel();
    world.terminals.block(blocked).await;
    let script = "trap '' HUP; echo $$ > new; mv new ready; exec sleep 1000";
    let mut starting = Box::pin(world.try_start(script));
    let begun = look_at_once(&mut starting).await;
    assert!(begun.is_none(), "it has to wait");

    {
        let mut sessions = world.terminals.sessions();
        sessions.is_closed = true;
        release.send(()).expect("should go on");
        // Whoever starts it can't note it as long as this has the lock.
        while !folder.join("ready").exists() {
            thread::sleep(Duration::from_millis(5));
        }
    }

    let refused = starting.await.err();
    let expected = "The engine is stopping, so no session starts any more.";
    assert_eq!(refused.as_deref(), Some(expected));
    let id = fs::read_to_string(folder.join("ready")).expect("an ID");
    let process = format!("/proc/{}", id.trim());
    assert!(!fs::exists(process).expect("Linux"), "it still runs");
}

/// What it says now, without waiting.
async fn look_at_once<T>(work: &mut (impl Future<Output = T> + Unpin)) -> Option<T> {
    tokio::select! {
        biased;
        done = work => Some(done),
        () = std::future::ready(()) => None,
    }
}

#[tokio::test]
async fn the_end_of_all_comes_in_time_even_if_their_thread_hangs() {
    let world = World::new();
    let session = world.start("sleep 1000").await;
    let (release, blocked) = mpsc::channel::<()>();
    world.terminals.block(blocked).await;

    let ending = world.terminals.end_all(Duration::from_millis(200));
    let left = timeout(Duration::from_secs(20), ending).await;

    assert_eq!(left, Ok(vec![(session.id, Vec::new())]));
    drop(release);
}
