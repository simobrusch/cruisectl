//! What a push may have sent, although nobody has seen it at the remote.

use std::fs;
use std::time::Duration;

use tokio::time::sleep;

use super::slow::{GONE, asks_after_the_branch_is_deleted, comes_back, set_times};
use super::world::{BRANCH, World};
use crate::git::push::outcome;
use crate::git::run::Output;
use crate::git::{Commit, GitError, Kept, WorkFolder};

/// What a clone says about its pushes.
fn notes(world: &World, folder: &WorkFolder) -> String {
    world.git_in(folder.path(), &["for-each-ref", "refs/agent"])
}

/// The only commit has a tag now, and the branch is back at the start.
async fn is_never_removed(world: &World, folder: &WorkFolder) {
    world.git_in(folder.path(), &["tag", "backup"]);
    world.git_in(folder.path(), &["reset", "--quiet", "--hard", "HEAD~1"]);

    let removed = world.remove(folder).await;

    assert_eq!(removed, Err(Kept::Unpushed));
    assert!(folder.path().exists());
}

#[tokio::test]
async fn a_commit_that_never_arrived_is_not_taken_for_a_pushed_one() {
    let mut world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/pre-receive", &format!("{GONE}; sleep 60"));
    set_times(&mut world, |times| times.upload = Duration::from_secs(3));
    let pushed = world.push(&folder).await;
    assert_eq!(pushed, Err(GitError::PushCut(BRANCH.to_string())));
    comes_back(&world);

    is_never_removed(&world, &folder).await;
}

#[tokio::test]
async fn a_damaged_list_does_not_make_a_commit_a_pushed_one() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let store = world.folders.store();
    fs::write(store.beside(".before"), "half").expect("write");
    store.fetch().await.expect("fetch");

    is_never_removed(&world, &folder).await;
}

/// Git ends as if the network was gone, after the remote has the branch.
#[tokio::test]
async fn a_push_that_lost_its_connection_is_remembered() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    let hook = format!("[ \"$1\" = committed ] || exit 0\n{GONE}; kill -9 $PPID");
    world.script("remote/hooks/reference-transaction", &hook);

    let pushed = world.push(&folder).await;

    assert!(matches!(pushed, Err(GitError::Failed(_))), "{pushed:?}");
    let branch = world.path("remote/refs/heads").join(BRANCH);
    assert!(branch.exists(), "the remote has it");
    asks_after_the_branch_is_deleted(&world, &folder).await;
}

/// The connection was lost, but the fetch after it shows the branch.
#[tokio::test]
async fn a_push_that_lost_its_connection_can_still_have_worked() {
    let world = World::new().await;
    let folder = world.create().await;
    let commit = world.work(&folder, "round.rs");
    let hook = "[ \"$1\" = committed ] || exit 0\nkill -9 $PPID";
    world.script("remote/hooks/reference-transaction", hook);

    assert_eq!(world.push(&folder).await, Ok(commit));

    assert_eq!(notes(&world, &folder), "");
}

/// As if the program had crashed.
#[tokio::test]
async fn a_push_that_nobody_waits_for_is_remembered() {
    let world = World::new().await;
    let folder = world.create().await;
    world.work(&folder, "round.rs");
    world.script("remote/hooks/post-receive", "touch started; sleep 60");
    let started = async {
        while !world.path("remote/started").exists() {
            sleep(Duration::from_millis(10)).await;
        }
    };

    tokio::select! {
        pushed = world.push(&folder) => panic!("too early: {pushed:?}"),
        () = started => {}
    }

    asks_after_the_branch_is_deleted(&world, &folder).await;
}

/// The remote has said no, or has the branch.
#[tokio::test]
async fn a_note_goes_when_it_is_known_what_happened() {
    let world = World::new().await;
    let folder = world.create().await;
    let commit = world.work(&folder, "round.rs");
    world.script("remote/hooks/pre-receive", "exit 1");
    let pushed = world.push(&folder).await;
    assert!(matches!(pushed, Err(GitError::Rejected(_))), "{pushed:?}");
    assert_eq!(notes(&world, &folder), "", "rejected");
    comes_back(&world);
    assert_eq!(world.push(&folder).await, Ok(commit), "no question");
    assert_eq!(notes(&world, &folder), "", "arrived");

    let more = world.work(&folder, "more.rs");
    world.script("remote/hooks/post-receive", GONE);
    world.push(&folder).await.expect("the remote has it");
    assert_eq!(notes(&world, &folder).lines().count(), 1);
    comes_back(&world);
    assert_eq!(world.push(&folder).await, Ok(more), "it is there");
    assert_eq!(notes(&world, &folder), "", "the next fetch shows it");
    let last = world.work(&folder, "last.rs");
    assert_eq!(world.push(&folder).await, Ok(last), "no question");
    assert_eq!(notes(&world, &folder), "", "arrived as well");
}

/// Someone may have deleted the branch before the first look at it.
#[tokio::test]
async fn a_note_stays_until_a_push_with_it_has_arrived() {
    let world = World::new().await;
    let folder = world.create().await;
    let commit = world.work(&folder, "round.rs");
    let gone = format!("git update-ref -d refs/heads/{BRANCH}");
    world.script("remote/hooks/post-receive", &gone);
    world.push(&folder).await.expect("the remote had it");
    let agreed = [commit.clone()];
    let push = async |tip: &Commit| world.folders.push(&folder, tip, &agreed, &[]).await;
    // The remote says no to what the user agreed to: nothing new is known about
    // the first push.
    world.script("remote/hooks/pre-receive", "exit 1");
    for has_more in [false, true] {
        let tip = if has_more {
            world.work(&folder, "more.rs")
        } else {
            commit.clone()
        };
        let pushed = push(&tip).await;
        assert!(matches!(pushed, Err(GitError::Rejected(_))), "{pushed:?}");
        let pushed = world.push(&folder).await;
        assert!(matches!(pushed, Err(GitError::Deleted(_))), "{pushed:?}");
    }

    comes_back(&world);
    push(&world.commit_of(folder.path(), "HEAD"))
        .await
        .expect("push");

    assert_eq!(notes(&world, &folder), "");
    world.remove(&folder).await.expect("all is pushed");
}

/// Git writes the same sign for it as for a no.
#[test]
fn a_remote_that_did_not_answer_has_not_said_no() {
    let target = format!("a:refs/heads/{BRANCH}");
    let answer = |note: &str| {
        let output = Output {
            code: Some(1),
            text: format!("To there\n!\t{target}\t{note}\nDone\n").into_bytes(),
            errors: "it is gone".to_string(),
        };
        outcome(&output, &target)
    };

    let silent = answer("[remote failure] (remote failed to report status)");
    let no = answer("[remote rejected] (hook declined)");

    assert_eq!(silent, Err(GitError::Failed("it is gone".to_string())));
    let why = "[remote rejected] (hook declined)".to_string();
    assert_eq!(no, Err(GitError::Rejected(why)));
}
