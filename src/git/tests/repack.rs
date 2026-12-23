//! The store is packed anew.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use super::world::{BRANCH, World};
use crate::git::lock::Lock;
use crate::git::repack::Most;

const NONE: Most = Most { packs: 0, loose: 0 };

#[tokio::test]
async fn packing_the_store_anew_loses_nothing() {
    let world = World::new().await;
    let folder = world.create().await;
    // The remote removes a commit that a clone still needs.
    let gone = world.colleague_pushes("main");
    world.folders.store().fetch().await.expect("fetch");
    let used = world.create_for("feat/PAY-7").await;
    let store = world.folders.store();
    assert_eq!(store.repack(NONE).await, Ok(true), "now it is in a pack");
    world.git_in("colleague", &["commit", "--quiet", "--amend", "-m", "new"]);
    world.git_in(
        "colleague",
        &["push", "--quiet", "--force", "origin", "main"],
    );
    world.folders.store().fetch().await.expect("fetch");
    assert_eq!(store.repack(Most::default()).await, Ok(false), "not needed");

    assert_eq!(store.repack(NONE).await, Ok(true));

    let packs = fs::read_dir(store.objects().join("pack")).expect("list");
    let packs = packs.flatten().map(|entry| entry.path());
    let packs = packs.filter(|path| path.extension().is_some_and(|x| x == "pack"));
    assert_eq!(packs.count(), 1);
    for folder in [&folder, &used] {
        world.git_in(folder.path(), &["fsck", "--strict"]);
    }
    assert_eq!(world.commit_of(used.path(), "HEAD"), gone);
}

/// As at the start of the program, when a big repo takes minutes to pack.
#[tokio::test]
async fn everyone_can_go_on_while_the_store_is_packed() {
    let world = World::new().await;
    let store = world.folders.store();
    let waiting = AtomicBool::new(true);
    let packing = async {
        let mut rounds = 0;
        while waiting.load(Ordering::Relaxed) {
            store.repack(NONE).await.expect("repack");
            rounds += 1;
        }
        rounds
    };
    let working = async {
        for number in 0..8 {
            let folder = world.create_for(&format!("feat/PAY-{number}")).await;
            world.work(&folder, "round.rs");
            let state = world.folders.state(&folder, None).await;
            assert_eq!(state.expect("state").untracked, 0);
            world.push(&folder).await.expect("push");
            world.remove(&folder).await.expect("remove");
        }
        waiting.store(false, Ordering::Relaxed);
    };

    let (rounds, ()) = tokio::join!(packing, working);

    assert!(rounds > 3, "both at once");
    world.git_in(store.path(), &["fsck", "--strict"]);
}

#[tokio::test]
async fn a_lock_on_a_story_or_the_store_stops_no_packing() {
    let world = World::new().await;
    let _story = world.folders.lock(BRANCH).await.expect("lock");
    let store = world.folders.store();
    let _fetch = Lock::try_take(&store.beside(".lock")).expect("lock");

    assert_eq!(store.repack(NONE).await, Ok(true));

    let _packing = Lock::try_take(&store.beside(".packing")).expect("lock");
    assert_eq!(store.repack(NONE).await, Ok(false), "only one at a time");
}
