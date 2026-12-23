use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::Duration;

use jiff::Timestamp;

use super::world::{BRANCH, World};
use crate::git::{Agreed, GitError, Kept, Taken};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[tokio::test]
async fn a_removed_work_folder_can_be_restored() {
    let world = World::new().await;
    let folder = world.pushed().await;
    world.remove(&folder).await.expect("remove");
    let trash = world.folders.trash().await.expect("trash");
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].branch, BRANCH);

    let restored = world.folders.restore(&trash[0]).await;

    assert_eq!(restored, Ok(folder.clone()));
    assert_eq!(world.git_in(folder.path(), &["status", "--porcelain"]), "");
    assert!(folder.path().join("round.rs").exists());
    assert_eq!(world.folders.trash().await, Ok(vec![]));
    assert!(world.folders.restore(&trash[0]).await.is_err(), "only once");
}

#[tokio::test]
async fn a_new_work_folder_is_not_replaced_by_an_old_one() {
    let world = World::new().await;
    let folder = world.pushed().await;
    let trashed = world.remove(&folder).await.expect("remove");
    let new = world.folders.adopt(BRANCH).await.expect("adopt").folder;

    let restored = world.folders.restore(&trashed).await;

    let taken = Taken::WorkFolder(new);
    assert_eq!(restored, Err(GitError::Taken(taken)));
    assert!(trashed.path.exists());
}

#[tokio::test]
async fn the_trash_is_deleted_after_two_weeks() {
    let world = World::new().await;
    let precious = world.path("home/precious");
    fs::create_dir(&precious).expect("folder");
    fs::write(precious.join("notes"), "mine").expect("write");
    let mut ages = Vec::new();
    for (branch, days) in [("feat/old", 15), ("feat/new", 13), ("feat/later", 0)] {
        let folder = world.create_for(branch).await;
        world.push(&folder).await.expect("push");
        let trashed = world.remove(&folder).await.expect("remove");
        symlink(&precious, trashed.path.join("link")).expect("link");
        let since = Timestamp::now() - DAY * days;
        let name = format!("{}~{}", since.as_millisecond(), branch.replace('/', "~"));
        fs::rename(&trashed.path, trashed.path.with_file_name(name)).expect("rename");
        ages.push(days);
    }

    let count = world.folders.clean_up().await;

    assert_eq!(count, Ok(1));
    let left = world.folders.trash().await.expect("trash");
    let left: Vec<&str> = left.iter().map(|trashed| trashed.branch.as_str()).collect();
    assert_eq!(left, ["feat/later", "feat/new"]);
    assert!(precious.join("notes").exists(), "links are not followed");
    assert_eq!(world.leftovers(), 0);
}

#[tokio::test]
async fn folders_that_are_closed_can_be_deleted() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new().await;
    let folder = world.pushed().await;
    let trashed = world.remove(&folder).await.expect("remove");
    let closed = trashed.path.join("cache/deep");
    fs::create_dir_all(&closed).expect("folder");
    fs::write(closed.join("file"), "x").expect("write");
    for path in [closed.as_path(), closed.parent().expect("folder")] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o500)).expect("chmod");
    }
    let old = trashed.path.with_file_name("1000~feat~old");
    fs::rename(&trashed.path, &old).expect("rename");

    assert_eq!(world.folders.clean_up().await, Ok(1));

    assert!(!old.exists());
    assert_eq!(world.leftovers(), 0);
}

/// Deeper than the number of files that a program may have open.
#[tokio::test]
async fn folders_that_are_very_deep_can_go_with_a_word_of_the_user() {
    let world = World::new().await;
    let folder = world.pushed().await;
    // In parts, since no path may be that long.
    let part: PathBuf = std::iter::repeat_n("d", 500).collect();
    for number in 1..=3 {
        let new = folder.path().join(number.to_string());
        fs::create_dir_all(new.join(&part)).expect("folders");
        let last = folder.path().join((number - 1).to_string());
        if last.exists() {
            fs::rename(last, new.join(&part).join("d")).expect("move");
        }
    }

    let kept = world.remove(&folder).await.expect_err("should stay");

    let Kept::TooDeep(paths) = kept else {
        panic!("should name them: {kept:?}");
    };
    assert!(folder.path().join(&paths[0]).exists());
    let state = world.folders.state(&folder, None).await.expect("state");
    assert_eq!(state.unseen, paths);
    let agreed = Agreed {
        too_deep: paths,
        ..Agreed::default()
    };
    let trashed = world.folders.remove(&folder, &agreed, None).await;
    let trashed = trashed.expect("remove");
    let old = trashed.path.with_file_name("1000~feat~old");
    fs::rename(&trashed.path, &old).expect("rename");
    assert_eq!(world.folders.clean_up().await, Ok(1));
    assert_eq!(world.leftovers(), 0);
}
