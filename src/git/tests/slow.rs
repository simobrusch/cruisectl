//! The network is slow or gone, or someone else is at work.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio::time::{sleep, timeout};

use super::removed::many_others;
use super::rewritten::{REMOVED, clean_main, with_unwanted};
use super::world::{BRANCH, World};
use crate::git::lock::Lock;
use crate::git::program::Times;
use crate::git::{GitError, WorkFolder};

/// After the remote has taken a push, nobody can read it any more.
pub const GONE: &str = "mv HEAD away";

pub fn set_times(world: &mut World, change: impl Fn(&mut Times)) {
    change(&mut world.folders.store.git.times);
}

/// The remote can be read again, and does nothing special any more.
pub fn comes_back(world: &World) {
    if world.path("remote/away").exists() {
        fs::rename(world.path("remote/away"), world.path("remote/HEAD")).expect("back");
    }
    fs::remove_dir_all(world.path("remote/hooks")).expect("delete");
}

/// The remote is there again, but has deleted the branch meanwhile.
pub async fn asks_after_the_branch_is_deleted(world: &World, folder: &WorkFolder) {
    comes_back(world);
    world.git_in("remote", &["branch", "-D", BRANCH]);
    let pushed = world.push(folder).await;
    let Err(GitError::Deleted(branches)) = pushed else {
        panic!("should ask: {pushed:?}");
    };
    assert_eq!(branches[0].name, BRANCH);
    assert_eq!(branches[0].commits.len(), 1);
}

#[tokio::test]
async fn a_push_is_remembered_if_the_fetch_after_it_fails() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/post-receive", GONE);

    world.push(&folder).await.expect("the remote has it");

    asks_after_the_branch_is_deleted(&world, &folder).await;
}

#[tokio::test]
async fn a_push_that_was_cut_off_is_remembered_as_well() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/post-receive", &format!("{GONE}; sleep 60"));
    set_times(&mut world, |times| times.upload = Duration::from_secs(3));

    let pushed = world.push(&folder).await;

    assert_eq!(pushed, Err(GitError::PushCut(BRANCH.to_string())));
    asks_after_the_branch_is_deleted(&world, &folder).await;
}

/// The fetch after it tells whether the commits arrived.
#[tokio::test]
async fn a_push_that_was_cut_off_can_still_have_worked() {
    for (hook, arrives) in [("post-receive", true), ("pre-receive", false)] {
        let mut world = World::new().await;
        let folder = world.create().await;
        let commit = world.work(&folder, "round.rs");
        let hook = world.script(&format!("remote/hooks/{hook}"), "sleep 60");
        set_times(&mut world, |times| times.upload = Duration::from_secs(3));

        let pushed = world.push(&folder).await;

        fs::remove_file(hook).expect("delete");
        if arrives {
            assert_eq!(pushed, Ok(commit));
        } else {
            assert_eq!(pushed, Err(GitError::PushCut(BRANCH.to_string())));
            assert_eq!(world.push(&folder).await, Ok(commit), "no question");
        }
    }
}

/// Neither the wait for others nor an upload counts as our own time.
#[tokio::test]
async fn the_time_of_others_does_not_count() {
    let mut world = World::new().await;
    let folder = world.create().await;
    let commit = world.work(&folder, "round.rs");
    set_times(&mut world, |times| times.story = Duration::from_secs(2));
    let story = world.folders.lock_file(BRANCH).expect("name");
    let story = Lock::try_take(&story).expect("lock").expect("free");
    let store = world.folders.store().lock().await.expect("lock");
    world.script("remote/hooks/pre-receive", "sleep 2.5");
    let wait = async {
        sleep(Duration::from_millis(2500)).await;
        drop(story);
        sleep(Duration::from_millis(2500)).await;
        drop(store);
    };

    let (pushed, ()) = tokio::join!(world.push(&folder), wait);

    assert_eq!(pushed, Ok(commit));
}

/// Git waits for a long time if it is called with the word in this file.
async fn slow_git(world: &mut World) -> PathBuf {
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output();
    let real = String::from_utf8(real.expect("sh").stdout).expect("text");
    let slow = world.path("slow");
    let script = format!(
        "case \" $* \" in *\" $(cat '{}' 2>/dev/null || echo none) \"*) sleep 60;; esac\nexec {} \"$@\"",
        slow.display(),
        real.trim()
    );
    world.script("bin/git", &script);
    let path = std::env::var("PATH").expect("PATH");
    let path = format!("{}:{path}", world.path("bin").display());
    world
        .link_with(&[("PATH", path.as_ref())], Times::default())
        .await;
    slow
}

/// The message names what was slow, and never the commits of the story.
#[tokio::test]
async fn a_slow_remote_and_a_busy_store_have_messages_of_their_own() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let slow = slow_git(&mut world).await;
    set_times(&mut world, |times| times.remote = Duration::from_secs(1));
    for step in ["fetch", "ls-remote"] {
        fs::write(&slow, step).expect("write");
        let pushed = world.push(&folder).await;
        assert_eq!(pushed, Err(GitError::RemoteTooSlow), "{step}");
    }

    fs::remove_file(&slow).expect("delete");
    let _lock = world.folders.store().lock().await.expect("lock");
    set_times(&mut world, |times| times.long = Duration::from_millis(100));
    let pushed = world.push(&folder).await;
    assert_eq!(pushed, Err(GitError::StoreBusy));
}

/// Nobody else may begin until Git has really ended.
#[tokio::test]
async fn a_push_that_nobody_waits_for_keeps_its_lock() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/pre-receive", "touch started; sleep 60");
    let lock = world.folders.lock_file(BRANCH).expect("name");
    let started = async {
        while !world.path("remote/started").exists() {
            sleep(Duration::from_millis(10)).await;
        }
    };

    tokio::select! {
        pushed = world.push(&folder) => panic!("too early: {pushed:?}"),
        () = started => {}
    }

    // Nothing else runs in this test until it waits for something.
    assert!(Lock::try_take(&lock).expect("lock").is_none());
    let free = async {
        while Lock::try_take(&lock).expect("lock").is_none() {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(20), free).await.expect("free");
}

/// Everybody else waits for the store meanwhile.
#[tokio::test]
async fn the_store_is_not_kept_for_long_to_compare() {
    for step in ["--exclude=refs/remotes/*", "rev-list"] {
        let mut world = World::new().await;
        let slow = slow_git(&mut world).await;
        let folder = with_unwanted(&world).await;
        clean_main(&world);
        many_others(&world).await;
        let store = world.folders.store();
        world.git_in("remote", &["branch", "one-more", "main"]);
        store.fetch().await.expect("fetch");
        world.git_in("remote", &["branch", "-D", "one-more"]);
        fs::write(&slow, step).expect("write");
        set_times(&mut world, |times| times.story = Duration::from_secs(2));
        let start = Instant::now();

        world.folders.store().fetch().await.expect("goes on");

        assert!(start.elapsed() < Duration::from_secs(20), "{step}");
        fs::remove_file(&slow).expect("delete");
        let kept = world.git_in(world.folders.store().path(), &REMOVED);
        assert!(kept.lines().count() > 2000, "{step}: nothing is forgotten");
        let pushed = world.push(&folder).await;
        assert!(pushed.is_err(), "{step}: {pushed:?}");
    }
}

/// Without a note in each story, nobody would ask later.
#[tokio::test]
async fn a_damaged_list_stays_until_every_story_has_its_note() {
    let mut world = World::new().await;
    let slow = slow_git(&mut world).await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let list = world.folders.store().beside(".before");
    fs::write(&list, "half").expect("write");
    fs::write(&slow, "refs/agent/sent/").expect("write");
    set_times(&mut world, |times| times.story = Duration::from_secs(2));

    let fetched = world.folders.store().fetch().await;

    assert_eq!(fetched, Err(GitError::TimedOut));
    assert!(list.exists());
    fs::remove_file(&slow).expect("delete");
    set_times(&mut world, |times| times.story = Duration::from_secs(60));
    let pushed = world.push(&folder).await;
    assert!(matches!(pushed, Err(GitError::Deleted(_))), "{pushed:?}");
}
