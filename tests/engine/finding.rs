//! One engine per database, found from everywhere.

use std::fs::{self, File};
use std::time::Duration;

use cruisectl::ui::client::connect_or_start;

use super::world::*;
use super::{MINE, assert_stopped, mode, text};

#[tokio::test]
async fn one_engine_per_home_whatever_the_runtime_folder_is() {
    let mut world = World::demo();
    let mut client = world.connect().await;
    act(&mut client, 1, move_story(MINE, "In Progress")).await;
    let (engine, socket) = (world.running(), world.paths.socket.clone());
    world.go_elsewhere();
    assert_ne!(world.paths.socket, socket);

    let mut other = world.connect().await;
    let seen = snapshot(&mut other, |_| true).await;
    let second = world.run(&["engine", "--demo"]).await;
    assert_eq!(world.running(), engine);
    let stop = world.run(&["stop", "--demo"]).await;

    assert_eq!(column(&seen, MINE), Some("In Progress"));
    assert_eq!(text(&second.stdout), "The engine is already running.\n");
    assert_stopped(&stop);
    assert!(says_bye(&mut client).await);
    assert!(!socket.exists());
}

#[tokio::test]
async fn an_emptied_runtime_folder_does_not_hide_the_engine() {
    let world = World::demo();
    let mut client = world.connect().await;
    let engine = world.running();
    fs::remove_dir_all(&world.paths.runtime_dir).expect("remove");

    let mut other = world.connect().await;
    act(&mut other, 1, move_story(MINE, "In Progress")).await;

    snapshot(&mut client, |s| column(s, MINE) == Some("In Progress")).await;
    assert_eq!(world.running(), engine);
    assert_eq!(world.starts(), 1);
    assert_eq!(mode(&world.paths.socket), 0o600);
    assert_eq!(mode(&world.paths.runtime_dir), 0o700);
    fs::remove_dir_all(&world.paths.runtime_dir).expect("remove");
    let stop = world.run(&["stop", "--demo"]).await;
    assert_stopped(&stop);
}

#[tokio::test]
async fn it_stays_reachable_after_a_logout() {
    if rustix::process::getuid().is_root() {
        return; // Nothing is read-only for root.
    }
    let mut world = World::demo();
    let mut client = world.connect().await;
    let (engine, socket) = (world.running(), world.paths.socket.clone());
    world.log_out();

    let mut same = world.connect().await;
    act(&mut same, 1, move_story(MINE, "In Progress")).await;
    world.go_elsewhere();
    let mut other = world.connect().await;

    snapshot(&mut client, |s| column(s, MINE) == Some("In Progress")).await;
    snapshot(&mut other, |s| column(s, MINE) == Some("In Progress")).await;
    assert_eq!((world.running(), world.starts()), (engine, 1));
    let moved = world.paths.data_dir.join("run");
    let moved = moved.join(socket.file_name().expect("a name"));
    assert_eq!(mode(&moved), 0o600);
    world.log_in();
    let stop = world.run(&["stop", "--demo"]).await;
    assert_stopped(&stop);
    assert!(!moved.exists());
}

#[tokio::test]
async fn it_starts_although_the_runtime_folder_cannot_be_made() {
    if rustix::process::getuid().is_root() {
        return; // Nothing is read-only for root.
    }
    let mut world = World::demo();
    world.log_out();

    let mut client = world.connect().await;
    act(&mut client, 1, move_story(MINE, "In Progress")).await;
    world.go_elsewhere();
    let mut other = world.connect().await;

    snapshot(&mut other, |s| column(s, MINE) == Some("In Progress")).await;
    assert_eq!(world.starts(), 1);
    assert_eq!(mode(&world.paths.socket), 0o600);
    assert_eq!(mode(&world.paths.runtime_dir), 0o700);
    world.log_in();
}

#[tokio::test]
async fn starts_from_two_environments_end_with_one_engine() {
    let world = World::demo();
    let (program, paths) = world.elsewhere();
    let there = connect_or_start(&program, &paths, true);

    let (mut here, there) = tokio::join!(world.connect(), there);
    let mut there = there.expect("should connect");
    act(&mut here, 1, move_story(MINE, "In Progress")).await;

    snapshot(&mut there, |s| column(s, MINE) == Some("In Progress")).await;
    until("one engine is left", || world.running().len() == 1).await;
}

#[tokio::test]
async fn it_waits_for_an_engine_that_is_still_stopping() {
    let world = World::demo();
    world.paths.create_dirs().expect("folders");
    let stopping = File::create(&world.paths.lock).expect("create");
    stopping.try_lock().expect("should lock");
    // The first try has to find the lock taken.
    let mut connecting = std::pin::pin!(world.connect());
    let early = tokio::time::timeout(Duration::from_millis(100), &mut connecting).await;
    assert!(early.is_err());
    assert_eq!(world.starts(), 0);

    drop(stopping);
    let mut client = connecting.await;

    snapshot(&mut client, |s| !s.stories.is_empty()).await;
}

#[tokio::test]
async fn an_engine_that_lost_the_race_is_started_again() {
    let world = World::demo();
    world.switch_on("ends-at-once");
    let win = async {
        until("two starts", || world.starts() >= 2).await;
        world.switch_off("ends-at-once");
    };

    let (mut client, ()) = tokio::join!(world.connect(), win);

    snapshot(&mut client, |s| !s.stories.is_empty()).await;
}
