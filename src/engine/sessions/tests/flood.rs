//! A program that writes without end must neither hold up the others nor fill
//! the memory. Nothing here depends on how fast the computer is.

use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use tokio::time::{sleep, timeout};

use super::support::*;
use crate::domain::SessionState;
use crate::engine::sessions::worker::Step;
use crate::protocol::{Input, ToUi};
use crate::terminal::{Held, Key, KeyName, Size};

const MEBIBYTE: usize = 1024 * 1024;
/// To clear a large screen takes a few bytes, but the emulator long.
const COSTLY: &str = "exec yes \"$(printf '\\033[2J')\"";
const LARGE: Size = Size {
    columns: 300,
    rows: 100,
};

fn flood(bytes: usize) -> String {
    format!(
        "yes 'a line of a program that has far too much to say' | head -c {bytes}; \
         echo; echo over; read -r x"
    )
}

/// What this process has in memory, in bytes.
fn memory() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find(|line| line.starts_with("VmRSS"));
    let kilobytes = line.and_then(|line| line.split_whitespace().nth(1));
    let kilobytes = kilobytes.and_then(|x| x.parse::<usize>().ok());
    kilobytes.expect("a number") * 1024
}

/// While this program runs, another one still gets each key and answers.
async fn others_go_on_during(script: &str, size: Size) {
    let world = World::new();
    let quiet = world.start("stty -icanon; cat").await;
    let mut typing = world.look_at(&quiet, SIZE);
    typing.next().await;
    let flooding = world.start(script).await;
    let mut watching = world.look_at(&flooding, size);
    watching.next().await;

    for key in "abcdefghijklmnopqrstuvwxyz".chars() {
        typing.press(KeyName::Character(key)).await;
        typing.until(&key.to_string()).await;
    }

    assert!(!flooding.news.borrow().state.is_over(), "it never ends");
}

#[tokio::test]
async fn a_flood_leaves_the_others_their_turns() {
    others_go_on_during("exec yes", SIZE).await;
}

#[tokio::test]
async fn output_that_costs_much_leaves_the_others_their_turns() {
    others_go_on_during(COSTLY, LARGE).await;
}

/// Counted in turns, since their length depends on the computer.
#[tokio::test]
async fn a_key_waits_for_at_most_two_turns_of_a_flood() {
    let world = World::new();
    let quiet = world.start("stty -icanon; cat").await;
    let flooding = world.start(COSTLY).await;
    let typing = world.look_at(&quiet, SIZE);
    let mut watching = world.look_at(&flooding, LARGE);
    watching.next().await;
    let (release, blocked) = mpsc::channel();
    world.terminals.block(blocked).await;
    // The flood fills its pipe, so it has something to do in each turn.
    sleep(Duration::from_millis(100)).await;
    let mut steps = Vec::new();
    world.terminals.steps().take();

    typing.press(KeyName::Character('a')).await;
    watching.press(KeyName::Character('b')).await;
    release.send(()).expect("should go on");
    let keys = [quiet.id, flooding.id].map(|id| (id, Step::Input));
    let both = async {
        while !keys.iter().all(|key| steps.contains(key)) {
            sleep(Duration::from_millis(1)).await;
            steps.extend(world.terminals.steps().take());
        }
    };
    timeout(PATIENCE, both).await.expect("both get their key");

    for key in keys {
        let before = steps.iter().take_while(|step| **step != key);
        let turn = (flooding.id, Step::TurnOver);
        let turns = before.filter(|step| **step == turn).count();
        assert!(turns <= 2, "{turns} turns");
    }
}

#[tokio::test]
async fn whoever_was_away_gets_the_newest_view_and_not_all() {
    let world = World::new();
    let flooding = world.start(&flood(MEBIBYTE)).await;
    let mut watching = world.look_at(&flooding, SIZE);
    let mut away = world.look_at(&flooding, SIZE);
    watching.until("over").await;

    let mut views = 0;
    while !away.text().contains("over") {
        assert!(matches!(away.next().await, ToUi::View { .. }));
        views += 1;
    }

    // The last one may have come while it took the one before.
    assert!(views <= 2, "{views} views");
}

/// The memory of a process counts everything in it, so this runs in one of its
/// own, away from other tests.
#[test]
fn a_flood_takes_at_most_twice_the_memory_of_its_history() {
    let (_, tests) = module_path!().split_once("::").expect("a module");
    let output = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", "--ignored", "--test-threads=1"])
        .arg(format!("{tests}::measures_the_memory_of_a_flood"))
        .output();
    let output = output.expect("should run");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains(" 1 passed"), "{said}");
}

/// The limit is far less than what the program writes.
#[tokio::test]
#[ignore = "another test runs it alone"]
async fn measures_the_memory_of_a_flood() {
    let history = 8 * MEBIBYTE;
    let world = World::with_history(history);
    // The first session also starts the thread.
    world.start("true").await.end().await;
    let before = memory();
    let flooding = world.start(&flood(24 * MEBIBYTE)).await;
    let mut looker = world.look_at(&flooding, SIZE);

    looker.until("over").await;

    let grown = memory().saturating_sub(before);
    assert!(grown <= 2 * history, "{grown} bytes more");
}

#[tokio::test]
async fn a_flood_can_be_stopped_and_looked_at_later() {
    let world = World::new();
    let mut session = world.start("exec yes").await;
    let mut first = world.look_at(&session, SIZE);
    first.until("y\ny").await;

    let mut late = world.look_at(&session, SIZE);
    let message = late.next().await;
    assert!(
        matches!(message, ToUi::View { whole: true, .. }),
        "{message:?}"
    );
    assert!(late.text().starts_with("y\ny\n"), "{}", late.text());

    world.terminals.stop(session.id).expect("should stop");
    assert!(matches!(session.end().await.state, SessionState::Ended(_)));
}

#[tokio::test]
async fn ctrl_c_gets_through_to_a_flooding_program() {
    let world = World::new();
    let mut session = world.start("exec yes").await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("y").await;
    let key = Key {
        held: Held::CTRL,
        ..Key::new(KeyName::Character('c'))
    };

    looker.send(Input::Key(key)).await.expect("should send");

    let state = session.end().await.state;
    assert_eq!(state, SessionState::Failed("Signal 2 ended it.".into()));
}
